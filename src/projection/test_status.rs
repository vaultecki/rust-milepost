use std::fmt;

use serde::Serialize;

use crate::model::{EventKind, Id, TestDef, TestResult};
use crate::store::TaskRecord;

/// The state of one test for the current commit (section 9.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestProjection {
    pub test: String,
    pub status: TestStatus,
    /// The run that decides, if there is one.
    pub event: Option<Id>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TestStatus {
    /// There is no run for the current commit.
    Missing,
    /// The test or a contract has changed since, or a contract is unreadable.
    Outdated,
    Pass,
    Fail,
    Timeout,
    Error,
}

impl TestStatus {
    /// Whether running the test is the way to a valid result.
    pub fn needs_run(self) -> bool {
        matches!(self, Self::Missing | Self::Outdated)
    }
}

impl From<TestResult> for TestStatus {
    fn from(result: TestResult) -> Self {
        match result {
            TestResult::Pass => Self::Pass,
            TestResult::Fail => Self::Fail,
            TestResult::Timeout => Self::Timeout,
            TestResult::Error => Self::Error,
        }
    }
}

impl fmt::Display for TestStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Missing => "missing",
            Self::Outdated => "outdated",
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::Timeout => "timeout",
            Self::Error => "error",
        })
    }
}

pub(super) fn project(record: &TaskRecord, current_commit: Option<&str>) -> Vec<TestProjection> {
    let tests = record.task.tests.iter();
    tests
        .map(|test| project_test(record, test, current_commit))
        .collect()
}

/// Only the newest run for the current commit counts, whatever its result.
fn project_test(record: &TaskRecord, test: &TestDef, commit: Option<&str>) -> TestProjection {
    let newest = record
        .events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::TestRun(run)
                if run.test == test.id && Some(run.commit.as_str()) == commit =>
            {
                Some((event.sort_key(), run))
            }
            _ => None,
        })
        .max_by_key(|(key, _)| *key);
    let status = match newest {
        None => TestStatus::Missing,
        Some((_, run))
            if run.test_hash != test.hash()
                || record.contracts_hash.as_ref() != Ok(&run.contracts_hash) =>
        {
            TestStatus::Outdated
        }
        Some((_, run)) => run.result.into(),
    };
    TestProjection {
        test: test.id.clone(),
        status,
        event: newest.map(|((_, id), _)| id),
    }
}
