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

/// Ignores guards, but not the workflow itself (section 9.3).
#[derive(Debug, Clone, Copy)]
pub struct Force<'a> {
    pub reason: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MoveError {
    #[error("task {0} does not exist")]
    TaskNotFound(Id),
    #[error("task {0} has unreadable events, so its state is unknown")]
    EventsUnreadable(Id),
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
    #[error("transition from '{from}' to '{to}' is blocked: {}", join(failures))]
    GuardsFailed {
        from: String,
        to: String,
        failures: Vec<GuardFailure>,
    },
    #[error("a forced transition needs a reason")]
    MissingReason,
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
    if !record.events_complete {
        return Err(MoveError::EventsUnreadable(id));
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

    // A move that resolves a fork is only checked for a valid target state
    // (section 9.2), so neither rules nor guards apply.
    if !derived.chain.is_conflict() {
        let rule = find_rule(workflow, from, to).ok_or_else(|| MoveError::InvalidTransition {
            from: from.clone(),
            to: to.to_owned(),
            allowed: allowed_targets(workflow, from),
        })?;
        if force.is_none() {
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
/// wildcard does not cover the target itself, since that would be no change.
fn find_rule<'a>(workflow: &'a Workflow, from: &str, to: &str) -> Option<&'a TransitionRule> {
    let rule = |wanted: &str| {
        workflow
            .transitions
            .iter()
            .find(|rule| rule.from == wanted && rule.to == to)
    };
    rule(from).or_else(|| (from != to).then(|| rule(TransitionRule::ANY)).flatten())
}

fn allowed_targets(workflow: &Workflow, from: &str) -> Vec<String> {
    workflow
        .states
        .keys()
        .filter(|to| find_rule(workflow, from, to).is_some())
        .cloned()
        .collect()
}
