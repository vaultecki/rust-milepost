use std::path::PathBuf;

use super::guards::{CommitGraph, GuardContext, GuardFailure, evaluate};
use crate::model::{Id, Transition, TransitionRule, Workflow};
use crate::projection::Projection;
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

    // Normally one state; when resolving a fork, those of all heads with the
    // provisional one first (section 9.2).
    let resolving = derived.chain.is_conflict();
    let sources: Vec<&str> = if resolving {
        let states = derived.chain.head_states.iter();
        states.rev().map(String::as_str).collect()
    } else {
        vec![from]
    };
    let rule = sources
        .iter()
        .find_map(|source| find_rule(workflow, source, to, resolving));
    match (rule, force) {
        (Some(_), Some(_)) => {}
        (Some(rule), None) => {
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
                .filter(|to| {
                    let mut sources = sources.iter();
                    sources.any(|source| find_rule(workflow, source, to, resolving).is_some())
                })
                .cloned()
                .collect();
            let to = to.to_owned();
            return Err(if resolving {
                MoveError::ResolutionNeedsForce {
                    heads: sources.into_iter().map(str::to_owned).collect(),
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

    Ok(Transition {
        from: from.clone(),
        to: to.to_owned(),
        prev: derived.chain.next_prev.clone(),
        // `tests_pass` only succeeds without tests so far, and then there is
        // no evidence to record (section 9.4).
        evidence: None,
        forced: force.is_some(),
        reason: force.map(|force| force.reason.to_owned()),
    })
}

/// A rule for the exact state takes precedence over a wildcard rule. The
/// wildcard does not cover the target itself, since that would be no change,
/// except when resolving a fork: confirming a state is a decision there.
fn find_rule<'a>(
    workflow: &'a Workflow,
    from: &str,
    to: &str,
    resolving: bool,
) -> Option<&'a TransitionRule> {
    let rule = |wanted: &str| {
        workflow
            .transitions
            .iter()
            .find(|rule| rule.from == wanted && rule.to == to)
    };
    rule(from).or_else(|| {
        (resolving || from != to)
            .then(|| rule(TransitionRule::ANY))
            .flatten()
    })
}
