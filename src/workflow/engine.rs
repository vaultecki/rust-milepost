use std::path::PathBuf;

use super::guards::{CommitGraph, GuardContext, GuardFailure, evaluate};
use crate::model::{Guard, Id, Transition, TransitionRule, Workflow};
use crate::projection::{Chain, Projection};
use crate::store::Snapshot;

#[derive(Debug, Clone, Copy)]
pub struct MoveRequest<'a> {
    pub task: Id,
    pub to: &'a str,
    pub force: Option<Force<'a>>,
}

/// Ignores guards. The transition must still exist in the workflow, unless the
/// current state is undefined or a fork is resolved (section 9.3).
#[derive(Debug, Clone, Copy)]
pub struct Force<'a> {
    pub reason: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MoveError {
    #[error("task {0} does not exist")]
    TaskNotFound(Id),
    #[error(
        "the state of task {task} is unknown, because these events are unreadable: {}",
        join_paths(paths)
    )]
    EventsUnreadable { task: Id, paths: Vec<PathBuf> },
    #[error("there is no valid workflow '{0}'")]
    WorkflowUnavailable(String),
    #[error("state '{to}' is not defined; possible states: {}", states.join(", "))]
    UnknownState { to: String, states: Vec<String> },
    #[error("no transition from '{from}' to '{to}'; possible targets: {}", allowed.join(", "))]
    InvalidTransition {
        from: String,
        to: String,
        allowed: Vec<String>,
    },
    #[error(
        "the task has parallel transitions to {}, and the workflow leads from none of them to '{to}'; \
         force the move or choose one of: {}",
        heads.join(", "),
        allowed.join(", ")
    )]
    ResolutionNeedsForce {
        /// States of the heads, the provisional one first.
        heads: Vec<String>,
        to: String,
        allowed: Vec<String>,
    },
    #[error("transition from '{from}' to '{to}' is blocked: {}", join(failures))]
    GuardsFailed {
        from: String,
        to: String,
        failures: Vec<GuardFailure>,
    },
    #[error("a forced transition needs a reason")]
    MissingReason,
}

fn join_paths(paths: &[PathBuf]) -> String {
    let texts: Vec<String> = paths
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    texts.join(", ")
}

fn join(failures: &[GuardFailure]) -> String {
    let texts: Vec<String> = failures.iter().map(GuardFailure::to_string).collect();
    texts.join("; ")
}

/// Checks the requested move and returns the transition to be stored.
/// Writes nothing itself.
pub fn plan_move(
    snapshot: &Snapshot,
    projection: &Projection,
    commits: &dyn CommitGraph,
    request: MoveRequest<'_>,
) -> Result<Transition, MoveError> {
    let MoveRequest {
        task: id,
        to,
        force,
    } = request;
    let (Some(record), Some(derived)) = (snapshot.tasks.get(&id), projection.tasks.get(&id)) else {
        return Err(MoveError::TaskNotFound(id));
    };
    if !record.events_complete() {
        return Err(MoveError::EventsUnreadable {
            task: id,
            paths: record.unreadable_events.clone(),
        });
    }
    let kind = &record.task.kind;
    let (Some(workflow), Some(from)) = (snapshot.workflows.get(kind), &derived.state) else {
        return Err(MoveError::WorkflowUnavailable(kind.clone()));
    };
    if force.is_some_and(|force| force.reason.trim().is_empty()) {
        return Err(MoveError::MissingReason);
    }
    if !workflow.states.contains_key(to) {
        return Err(MoveError::UnknownState {
            to: to.to_owned(),
            states: workflow.states.keys().cloned().collect(),
        });
    }

    let resolving = derived.chain.is_conflict();
    let applicable = |to: &str| {
        if resolving {
            find_resolving_rule(workflow, &derived.chain, to)
        } else {
            find_rule(workflow, from, to).map(|rule| (rule, from.as_str()))
        }
    };
    let rule = applicable(to);
    match (rule, force) {
        (Some(_), Some(_)) => {}
        (Some((rule, _)), None) => {
            let context = GuardContext {
                record,
                derived,
                commits,
            };
            let failures = evaluate(&rule.guards, &context);
            if !failures.is_empty() {
                return Err(MoveError::GuardsFailed {
                    from: from.clone(),
                    to: to.to_owned(),
                    failures,
                });
            }
        }
        // There may be no regular way on from here, so force may set any state.
        (None, Some(_)) if resolving || !workflow.states.contains_key(from) => {}
        (None, _) => {
            let states = workflow.states.keys();
            let allowed = states
                .filter(|to| applicable(to).is_some())
                .cloned()
                .collect();
            let to = to.to_owned();
            return Err(if resolving {
                MoveError::ResolutionNeedsForce {
                    heads: derived
                        .chain
                        .head_moves
                        .iter()
                        .rev()
                        .map(|head| head.to.clone())
                        .collect(),
                    to,
                    allowed,
                }
            } else {
                MoveError::InvalidTransition {
                    from: from.clone(),
                    to,
                    allowed,
                }
            });
        }
    }

    // Unless forced, `from -> to` is a rule of the workflow (section 8.4).
    let from = match (rule, force) {
        (Some((_, source)), None) => source,
        _ => from,
    };
    // The runs that `tests_pass` relied on, if there are any tests.
    let evidence = match (rule, force) {
        (Some((rule, _)), None) if rule.guards.contains(&Guard::TestsPass) => {
            let runs: Vec<Id> = derived.tests.iter().filter_map(|test| test.event).collect();
            (!runs.is_empty()).then_some(runs)
        }
        _ => None,
    };
    Ok(Transition {
        from: from.to_owned(),
        to: to.to_owned(),
        prev: derived.chain.next_prev.clone(),
        evidence,
        forced: force.is_some(),
        reason: force.map(|force| force.reason.to_owned()),
    })
}

/// Finds the rule for a move that resolves a fork, and the state it starts from
/// (section 9.2). The newest head comes first in each step.
fn find_resolving_rule<'a>(
    workflow: &'a Workflow,
    chain: &'a Chain,
    to: &str,
) -> Option<(&'a TransitionRule, &'a str)> {
    let heads = || chain.head_moves.iter().rev();
    // Confirming a state is a decision here, so the wildcard covers it too.
    let onwards =
        |state: &str| exact_rule(workflow, state, to).or_else(|| wildcard_rule(workflow, to));
    heads()
        .find_map(|head| Some((onwards(&head.to)?, head.to.as_str())))
        // Otherwise a head can be confirmed under the conditions it was
        // reached with. A forced head was reached without any.
        .or_else(|| {
            heads()
                .filter(|head| head.to == to && !head.forced)
                .find_map(|head| {
                    let rule = find_rule(workflow, &head.from, &head.to)?;
                    Some((rule, head.from.as_str()))
                })
        })
}

/// The rule for a stored transition. `resolving` tells whether it has resolved
/// a fork, where the wildcard also covers the target itself.
pub(crate) fn rule_between<'a>(
    workflow: &'a Workflow,
    from: &str,
    to: &str,
    resolving: bool,
) -> Option<&'a TransitionRule> {
    find_rule(workflow, from, to)
        .or_else(|| resolving.then(|| wildcard_rule(workflow, to)).flatten())
}

/// A rule for the exact state takes precedence over a wildcard rule. The
/// wildcard does not cover the target itself, since that would be no change.
fn find_rule<'a>(workflow: &'a Workflow, from: &str, to: &str) -> Option<&'a TransitionRule> {
    exact_rule(workflow, from, to)
        .or_else(|| (from != to).then(|| wildcard_rule(workflow, to)).flatten())
}

fn wildcard_rule<'a>(workflow: &'a Workflow, to: &str) -> Option<&'a TransitionRule> {
    exact_rule(workflow, TransitionRule::ANY, to)
}

fn exact_rule<'a>(workflow: &'a Workflow, from: &str, to: &str) -> Option<&'a TransitionRule> {
    let mut rules = workflow.transitions.iter();
    rules.find(|rule| rule.from == from && rule.to == to)
}
