//! File formats of the PM repository (section 8).

mod config;
mod event;
mod hash;
mod id;
mod parse;
mod task;
mod workflow;

pub use config::{DEFAULT_TIMEOUT_SECS, LocalConfig, Marker, Repos};
pub use event::{Comment, Event, EventKind, Link, LinkKind, TestResult, TestRun, Transition};
pub use hash::{ContractFile, contracts_hash};
pub use id::{Id, InvalidId};
pub use parse::{FileFormat, FormatError, Violation, parse};
pub use task::{ContractPathError, Milestone, Story, Task, TestDef, check_contract_path};
pub use workflow::{Final, Guard, State, TransitionRule, Workflow};

/// The only version of the file formats this build reads and writes.
pub const SCHEMA_VERSION: u32 = 1;
