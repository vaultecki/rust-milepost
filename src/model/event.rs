use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::{Id, SCHEMA_VERSION};

/// An immutable entry in the history of a task (section 8.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub schema: u32,
    pub id: Id,
    /// Unix seconds. Only for display and deterministic sorting; the causal
    /// order of transitions is given by [`Transition::prev`].
    pub at: u64,
    pub by: String,
    #[serde(flatten)]
    pub kind: EventKind,
}

impl Event {
    /// Creates an event with a new id and the current time.
    pub fn new(by: impl Into<String>, kind: EventKind) -> Self {
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        Self {
            schema: SCHEMA_VERSION,
            id: Id::generate(),
            at,
            by: by.into(),
            kind,
        }
    }

    /// The order of events within a task.
    pub fn sort_key(&self) -> (u64, Id) {
        (self.at, self.id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventKind {
    Transition(Transition),
    Comment(Comment),
    Link(Link),
    TestRun(TestRun),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    pub from: String,
    pub to: String,
    /// The transitions this one builds on. More than one resolves a fork.
    pub prev: Vec<Id>,
    /// The `test_run` events that satisfied the `tests_pass` guard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<Vec<Id>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forced: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub kind: LinkKind,
    pub value: String,
    /// The commit the reference pointed to when the link was created.
    pub commit: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Commit,
    Branch,
    Release,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestRun {
    pub test: String,
    pub commit: String,
    pub test_hash: String,
    /// `None` if the task references no contracts.
    pub contracts_hash: Option<String>,
    pub result: TestResult,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// Seconds.
    pub duration: u64,
    /// Explains a [`TestResult::Error`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestResult {
    Pass,
    Fail,
    Timeout,
    /// The infrastructure failed, not the test.
    Error,
}
