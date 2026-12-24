use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use super::Violation;

/// The state machine of one task type (section 9.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workflow {
    pub schema: u32,
    #[serde(rename = "type")]
    pub kind: String,
    pub initial: String,
    pub states: BTreeMap<String, State>,
    pub transitions: Vec<TransitionRule>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    #[serde(rename = "final", default, skip_serializing_if = "Option::is_none")]
    pub final_: Option<Final>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Final {
    Success,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionRule {
    /// A state, or [`TransitionRule::ANY`].
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guards: Vec<Guard>,
}

impl TransitionRule {
    pub const ANY: &str = "*";
}

/// The fixed list of guards (section 9.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Guard {
    DepsDone,
    HasCommit,
    TestsPass,
    HasRelease,
}

impl fmt::Display for Guard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::DepsDone => "deps_done",
            Self::HasCommit => "has_commit",
            Self::TestsPass => "tests_pass",
            Self::HasRelease => "has_release",
        })
    }
}

impl Workflow {
    /// The validity rules the JSON schema cannot express. Reachability and
    /// the like only concern `verify`.
    pub(super) fn check(&self) -> Vec<Violation> {
        let mut violations = Vec::new();
        let mut require_state = |field: String, state: &str| {
            if !self.states.contains_key(state) {
                violations.push(Violation::new(
                    field,
                    format!("state '{state}' is not defined"),
                ));
            }
        };
        require_state("/initial".to_owned(), &self.initial);
        for (index, rule) in self.transitions.iter().enumerate() {
            if rule.from != TransitionRule::ANY {
                require_state(format!("/transitions/{index}/from"), &rule.from);
            }
            require_state(format!("/transitions/{index}/to"), &rule.to);
        }

        let mut seen = BTreeSet::new();
        for (index, rule) in self.transitions.iter().enumerate() {
            if !seen.insert((&rule.from, &rule.to)) {
                violations.push(Violation::new(
                    format!("/transitions/{index}"),
                    format!("duplicate transition {} -> {}", rule.from, rule.to),
                ));
            }
        }
        violations
    }
}
