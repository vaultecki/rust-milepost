use std::fmt;

use crate::model::{EventKind, Guard, Id, LinkKind};
use crate::projection::TaskProjection;
use crate::store::TaskRecord;

/// Answers questions about the history of code repositories.
pub trait CommitGraph {
    /// Whether `descendant` contains `ancestor`. A commit contains itself.
    fn is_ancestor(
        &self,
        repo: &str,
        ancestor: &str,
        descendant: &str,
    ) -> Result<bool, CommitGraphError>;
}

/// The repository or one of the commits is not available.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CommitGraphError(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardFailure {
    pub guard: Guard,
    pub reason: GuardFailureReason,
}

impl fmt::Display for GuardFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.guard, self.reason)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GuardFailureReason {
    #[error("dependencies are not completed successfully: {}", join(.0))]
    UnmetDependencies(Vec<Id>),
    #[error("no commit or branch is linked")]
    NoCommit,
    #[error("no release is linked")]
    NoRelease,
    #[error("no linked release contains the current commit {0}")]
    CommitNotReleased(String),
    #[error("cannot check whether a release contains the current commit: {0}")]
    HistoryUnavailable(CommitGraphError),
    /// Section 9.4 follows in phase 5. Until then the gate stays closed.
    #[error("test results cannot be evaluated yet")]
    TestsNotEvaluated,
}

fn join(ids: &[Id]) -> String {
    let ids: Vec<String> = ids.iter().map(Id::to_string).collect();
    ids.join(", ")
}

pub(super) struct GuardContext<'a> {
    pub record: &'a TaskRecord,
    pub derived: &'a TaskProjection,
    pub commits: &'a dyn CommitGraph,
}

/// Evaluates all guards, so that every failure can be reported at once.
pub(super) fn evaluate(guards: &[Guard], context: &GuardContext<'_>) -> Vec<GuardFailure> {
    guards
        .iter()
        .filter_map(|guard| {
            let result = match guard {
                Guard::DepsDone => deps_done(context),
                Guard::HasCommit => current_commit(context).map(|_| ()),
                Guard::TestsPass => tests_pass(context),
                Guard::HasRelease => has_release(context),
            };
            result.err().map(|reason| GuardFailure {
                guard: *guard,
                reason,
            })
        })
        .collect()
}

fn deps_done(context: &GuardContext<'_>) -> Result<(), GuardFailureReason> {
    let unmet = &context.derived.unmet_dependencies;
    if unmet.is_empty() {
        Ok(())
    } else {
        Err(GuardFailureReason::UnmetDependencies(unmet.clone()))
    }
}

/// A current commit exists exactly if a commit or branch is linked.
fn current_commit<'a>(context: &GuardContext<'a>) -> Result<&'a str, GuardFailureReason> {
    let commit = context.derived.current_commit.as_deref();
    commit.ok_or(GuardFailureReason::NoCommit)
}

fn tests_pass(context: &GuardContext<'_>) -> Result<(), GuardFailureReason> {
    if context.record.task.tests.is_empty() {
        Ok(())
    } else {
        Err(GuardFailureReason::TestsNotEvaluated)
    }
}

/// One release that contains the current commit is enough. Problems with other
/// releases only matter if there is none.
fn has_release(context: &GuardContext<'_>) -> Result<(), GuardFailureReason> {
    let current = current_commit(context)?;
    let mut failure = GuardFailureReason::NoRelease;
    for event in &context.record.events {
        let EventKind::Link(link) = &event.kind else {
            continue;
        };
        if link.kind != LinkKind::Release {
            continue;
        }
        let repo = &context.record.task.repo;
        match context.commits.is_ancestor(repo, current, &link.commit) {
            Ok(true) => return Ok(()),
            Ok(false) if !matches!(failure, GuardFailureReason::HistoryUnavailable(_)) => {
                failure = GuardFailureReason::CommitNotReleased(current.to_owned());
            }
            Ok(false) => {}
            Err(error) => failure = GuardFailureReason::HistoryUnavailable(error),
        }
    }
    Err(failure)
}
