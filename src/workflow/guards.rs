use std::fmt;

use crate::model::{EventKind, Guard, Id, LinkKind};
use crate::projection::{TaskProjection, TestProjection, TestStatus};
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

    /// Whether a part of the history is known to be missing locally.
    fn is_shallow(&self, _repo: &str) -> bool {
        false
    }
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
    #[error("no linked release contains the current commit {commit}{}", shallow_hint(*shallow))]
    CommitNotReleased { commit: String, shallow: bool },
    #[error("cannot check whether a release contains the current commit: {error}{}", shallow_hint(*shallow))]
    HistoryUnavailable {
        error: CommitGraphError,
        shallow: bool,
    },
    /// All tests of the task that have no valid passing run.
    #[error("tests have not passed for the current commit: {}", join_tests(.0))]
    TestsNotPassed(Vec<TestProjection>),
}

fn shallow_hint(shallow: bool) -> &'static str {
    if shallow {
        "; the repository is a shallow clone, so this may be caused by missing history \
         (git fetch --unshallow)"
    } else {
        ""
    }
}

fn join_tests(tests: &[TestProjection]) -> String {
    let tests: Vec<String> = tests
        .iter()
        .map(|test| format!("{} ({})", test.test, test.status))
        .collect();
    tests.join(", ")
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
    let tests = &context.derived.tests;
    if tests.is_empty() {
        return Ok(());
    }
    current_commit(context)?;
    let not_passed: Vec<_> = tests
        .iter()
        .filter(|test| test.status != TestStatus::Passed)
        .cloned()
        .collect();
    if not_passed.is_empty() {
        Ok(())
    } else {
        Err(GuardFailureReason::TestsNotPassed(not_passed))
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
            Ok(false) if !matches!(failure, GuardFailureReason::HistoryUnavailable { .. }) => {
                failure = GuardFailureReason::CommitNotReleased {
                    commit: current.to_owned(),
                    shallow: context.commits.is_shallow(repo),
                };
            }
            Ok(false) => {}
            Err(error) => {
                failure = GuardFailureReason::HistoryUnavailable {
                    error,
                    shallow: context.commits.is_shallow(repo),
                };
            }
        }
    }
    Err(failure)
}
