//! The implementation for Linux and macOS: process groups, signals, lock files
//! and private directories.

mod process;
mod workspace;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use super::{Interrupt, Job, Run, RunError};
use crate::code_repos::CodeRepos;
use crate::git::CodeRepo;
use crate::model::{
    ContractFile, Event, EventKind, LinkKind, TestDef, TestResult, TestRun, contracts_hash,
};
use crate::output::{note, warn};
use crate::store::read_contracts;
use process::End;
use workspace::Workspace;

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

/// Runs `tests` of the task one after the other and stores an event for each.
/// Definitions and contracts are taken as they are at the beginning.
pub fn run_tests(
    job: Job<'_>,
    by: &str,
    tests: &[TestDef],
    interrupt: &Interrupt,
) -> Result<Vec<Run>, RunError> {
    let mut runs = Vec::new();
    for_each_test(job, tests, interrupt, |test, contracts_hash, outcome| {
        // Created only now: `at` is the time at which the run ended.
        let event = Event::new(
            by,
            EventKind::TestRun(TestRun {
                test: test.id.clone(),
                commit: job.commit.to_owned(),
                test_hash: test.hash(),
                contracts_hash: contracts_hash.map(str::to_owned),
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
        Ok(())
    })?;
    Ok(runs)
}

/// Like [`run_tests`], but only returns the results with their exit codes and
/// stores nothing.
pub fn try_tests(
    job: Job<'_>,
    tests: &[TestDef],
    interrupt: &Interrupt,
) -> Result<Vec<(String, TestResult, Option<i32>)>, RunError> {
    let mut results = Vec::new();
    for_each_test(job, tests, interrupt, |test, _, outcome| {
        results.push((test.id.clone(), outcome.result, outcome.exit_code));
        Ok(())
    })?;
    Ok(results)
}

fn for_each_test(
    job: Job<'_>,
    tests: &[TestDef],
    interrupt: &Interrupt,
    mut finished: impl FnMut(&TestDef, Option<&str>, Outcome) -> Result<(), RunError>,
) -> Result<(), RunError> {
    let contracts = read_contracts(job.pm.root(), &job.task.contracts)?;
    let contracts_hash = contracts_hash(&contracts);
    let default_timeout = job.pm.local_config()?.default_timeout;
    let code = CodeRepos::new(job.pm).open(&job.task.repo)?;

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
        finished(test, contracts_hash.as_deref(), outcome)?;
    }
    Ok(())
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
