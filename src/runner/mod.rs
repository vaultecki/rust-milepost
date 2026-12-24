//! Runs the tests of a task and records the results (section 10).

#[cfg(unix)]
mod unix;
#[cfg(not(unix))]
mod unsupported;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::code_repos::CodeRepoError;
use crate::model::{Event, Task, TestResult};
use crate::store::{ContractError, PmRepo, StoreError};

#[cfg(unix)]
pub use unix::{run_tests, try_tests};
#[cfg(not(unix))]
pub use unsupported::{run_tests, try_tests};

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error(transparent)]
    Contract(#[from] ContractError),
    #[error(transparent)]
    CodeRepo(#[from] CodeRepoError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("cannot handle signals: {0}")]
    Signals(io::Error),
    #[error("running tests is not supported on this platform, only on Linux and macOS")]
    Unsupported,
    #[error("interrupted; the unfinished test was not recorded")]
    Interrupted,
}

/// Set when the user wants to stop, so that running tests end and everything
/// temporary is removed.
#[derive(Debug, Clone, Default)]
pub struct Interrupt(#[cfg_attr(not(unix), allow(dead_code))] Arc<AtomicBool>);

/// A recorded test run.
#[derive(Debug, Clone)]
pub struct Run {
    pub event: Event,
    pub result: TestResult,
    /// Output of the test, if it was started and the log could be written.
    pub log: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy)]
pub struct Job<'a> {
    pub pm: &'a PmRepo,
    pub task: &'a Task,
    pub commit: &'a str,
}
