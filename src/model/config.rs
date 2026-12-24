use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::SCHEMA_VERSION;

pub const DEFAULT_TIMEOUT_SECS: u64 = 60;

/// `milepost.json`, which identifies a directory as a PM repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    pub schema: u32,
    pub name: String,
}

/// `repos.json`: alias to remote URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repos {
    pub schema: u32,
    pub repos: BTreeMap<String, String>,
}

impl Default for Repos {
    fn default() -> Self {
        Self {
            schema: SCHEMA_VERSION,
            repos: BTreeMap::new(),
        }
    }
}

/// `.milepost/local.json`, which is never committed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalConfig {
    pub schema: u32,
    /// Alias to local checkout. Relative paths are relative to the PM root.
    #[serde(default)]
    pub paths: BTreeMap<String, PathBuf>,
    #[serde(default = "default_timeout")]
    pub default_timeout: u64,
    /// `None` means that `git config user.name` applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
}

fn default_timeout() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

impl Default for LocalConfig {
    fn default() -> Self {
        Self {
            schema: SCHEMA_VERSION,
            paths: BTreeMap::new(),
            default_timeout: DEFAULT_TIMEOUT_SECS,
            actor: None,
        }
    }
}
