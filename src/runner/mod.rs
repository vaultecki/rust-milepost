//! Runs the tests of a task and records the results (section 10).

mod process;
mod workspace;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use crate::code_repos::{CodeRepoError, CodeRepos};
use crate::git::CodeRepo;
use crate::model::{
    ContractFile, Event, EventKind, LinkKind, Task, TestDef, TestResult, TestRun, contracts_hash,
};
use crate::output::{note, warn};
use crate::store::{ContractError, PmRepo, StoreError, read_contracts};
use process::End;
use workspace::Workspace;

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
    #[error("interrupted; the unfinished test was not recorded")]
    Interrupted,
}

/// Set when the user wants to stop, so that running tests end and everything
/// temporary is removed.
#[derive(Debug, Clone, Default)]
pub struct Interrupt(Arc<AtomicBool>);

impl Interrupt {
    /// Reacts to Ctrl-C and to requests to terminate.
    pub fn on_signals() -> Result<Self, RunError> {
        let interrupt = Self::default();
        for signal in [SIGINT, SIGTERM, SIGHUP] {
            signal_hook::flag::register(signal, interrupt.0.clone()).map_err(RunError::Signals)?;
        }
        Ok(interrupt)
    }

    fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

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
    pub by: &'a str,
}

/// Runs `tests` of the task one after the other and stores an event for each.
/// Definitions and contracts are taken as they are at the beginning.
pub fn run_tests(
    job: Job<'_>,
    tests: &[TestDef],
    interrupt: &Interrupt,
) -> Result<Vec<Run>, RunError> {
    let contracts = read_contracts(job.pm.root(), &job.task.contracts)?;
    let contracts_hash = contracts_hash(&contracts);
    let default_timeout = job.pm.local_config()?.default_timeout;
    let code = CodeRepos::new(job.pm).open(&job.task.repo)?;

    let mut runs = Vec::new();
    for test in tests {
        let timeout = test.timeout.unwrap_or(default_timeout);
        note(format_args!(
            "running test '{}' (timeout {timeout} s)",
            test.id
        ));
        let start = Instant::now();
        let outcome = execute(&code, job.commit, &contracts, test, timeout, interrupt)
            .unwrap_or_else(|message| Outcome {
                result: TestResult::Error,
                exit_code: None,
                duration: start.elapsed(),
                message: Some(message),
                output: None,
            });
        if interrupt.is_set() {
            return Err(RunError::Interrupted);
        }

        // Created only now: `at` is the time at which the run ended.
        let event = Event::new(
            job.by,
            EventKind::TestRun(TestRun {
                test: test.id.clone(),
                commit: job.commit.to_owned(),
                test_hash: test.hash(),
                contracts_hash: contracts_hash.clone(),
                result: outcome.result,
                exit_code: outcome.exit_code,
                duration: outcome.duration.as_secs(),
                message: outcome.message,
            }),
        );
        let log = outcome
            .output
            .and_then(|output| write_log(job.pm.root(), &event, &output));
        job.pm.append_event(job.task.id, &event)?;
        runs.push(Run {
            event,
            result: outcome.result,
            log,
        });
    }
    Ok(runs)
}

struct Outcome {
    result: TestResult,
    exit_code: Option<i32>,
    duration: Duration,
    message: Option<String>,
    output: Option<Vec<u8>>,
}

/// Fails with a message if the infrastructure is the problem, not the test.
fn execute(
    code: &CodeRepo,
    commit: &str,
    contracts: &[ContractFile],
    test: &TestDef,
    timeout: u64,
    interrupt: &Interrupt,
) -> Result<Outcome, String> {
    code.resolve(LinkKind::Commit, commit)
        .map_err(|error| error.to_string())?;
    workspace::remove_leftovers(code);
    let workspace = Workspace::create(code, commit, contracts)?;
    if interrupt.is_set() {
        return Err("interrupted".to_owned());
    }
    let finished = process::run(
        &test.cmd,
        workspace.worktree(),
        workspace.contracts(),
        Duration::from_secs(timeout),
        interrupt,
    )
    .map_err(|error| format!("cannot start the test: {error}"))?;
    let (result, exit_code) = match finished.end {
        End::Exited(Some(0)) => (TestResult::Pass, Some(0)),
        // Without a code the process was terminated by a signal.
        End::Exited(code) => (TestResult::Fail, code),
        End::TimedOut => (TestResult::Timeout, None),
        End::Interrupted => return Err("interrupted".to_owned()),
    };
    Ok(Outcome {
        result,
        exit_code,
        duration: finished.duration,
        message: None,
        output: Some(finished.output),
    })
}

/// A missing log never makes a result invalid, so problems are only reported.
fn write_log(root: &Path, event: &Event, output: &[u8]) -> Option<PathBuf> {
    let dir = root.join(".milepost").join("logs");
    let path = dir.join(format!("{}.log", event.id));
    match fs::create_dir_all(&dir).and_then(|()| fs::write(&path, output)) {
        Ok(()) => Some(path),
        Err(error) => {
            warn(format_args!("cannot write {}: {error}", path.display()));
            None
        }
    }
}
