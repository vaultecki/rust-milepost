use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{Id, Violation};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone {
    pub schema: u32,
    pub id: Id,
    pub title: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Story {
    pub schema: u32,
    pub id: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub milestone: Option<Id>,
    pub title: String,
    #[serde(default)]
    pub description: String,
}

/// Master data of a task. Its status is derived from events, never stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub schema: u32,
    pub id: Id,
    /// Name of the workflow.
    #[serde(rename = "type")]
    pub kind: String,
    pub story: Id,
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// Alias from `repos.json`.
    pub repo: String,
    #[serde(default)]
    pub depends_on: Vec<Id>,
    /// Paths relative to the PM repository.
    #[serde(default)]
    pub contracts: Vec<String>,
    #[serde(default)]
    pub tests: Vec<TestDef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestDef {
    pub id: String,
    pub cmd: String,
    /// Seconds; `None` means that the local `default_timeout` applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u64>,
}

impl Task {
    pub(super) fn check(&self) -> Vec<Violation> {
        let mut violations = Vec::new();
        let mut seen = BTreeSet::new();
        for (index, test) in self.tests.iter().enumerate() {
            if !seen.insert(&test.id) {
                violations.push(Violation::new(
                    format!("/tests/{index}/id"),
                    format!("test id '{}' is used more than once", test.id),
                ));
            }
        }
        for (index, contract) in self.contracts.iter().enumerate() {
            if let Err(error) = check_contract_path(contract) {
                violations.push(Violation::new(
                    format!("/contracts/{index}"),
                    format!("'{contract}': {error}"),
                ));
            }
        }
        violations
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ContractPathError {
    #[error("contract paths must be relative and lie below contracts/")]
    OutsideContracts,
    #[error("contract paths must not contain '..'")]
    ParentDir,
    #[error("contract paths must not contain empty or '.' components")]
    NotNormalized,
}

/// Checks the spelling of a contract path (section 8.3). Whether the file
/// exists and is free of symlinks is up to the store.
pub fn check_contract_path(path: &str) -> Result<(), ContractPathError> {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.contains(&"..") {
        Err(ContractPathError::ParentDir)
    } else if parts.len() < 2 || parts[0] != "contracts" {
        Err(ContractPathError::OutsideContracts)
    } else if parts.iter().any(|part| part.is_empty() || *part == ".") {
        Err(ContractPathError::NotNormalized)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_paths() {
        use ContractPathError::*;
        assert_eq!(check_contract_path("contracts/a/user.schema.json"), Ok(()));
        assert_eq!(check_contract_path("contracts/a..b.json"), Ok(()));
        for (path, error) in [
            ("contracts/../repos.json", ParentDir),
            ("contracts/a/..", ParentDir),
            ("/contracts/a.json", OutsideContracts),
            ("schemas/a.json", OutsideContracts),
            ("contracts", OutsideContracts),
            ("contracts/", NotNormalized),
            ("contracts//a.json", NotNormalized),
            ("contracts/./a.json", NotNormalized),
        ] {
            assert_eq!(check_contract_path(path), Err(error), "{path}");
        }
    }
}
