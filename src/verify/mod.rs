//! Checks a whole PM repository (section 11). Only reports, never changes
//! anything.

mod history;
mod repos;
mod structure;

use serde::Serialize;

use crate::code_repos::CodeRepos;
use crate::git;
use crate::model::{Id, Task};
use crate::projection::{Category, Projection, TestStatus};
use crate::runner::{Interrupt, Job, RunError, try_tests};
use crate::store::{ContractError, PmRepo, Snapshot, resolve_contract};

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Check linked commits and tags in the code repositories.
    pub repos: bool,
    /// Run tests again that count as passed.
    pub rerun: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    pub errors: Vec<Finding>,
    pub warnings: Vec<Finding>,
    pub forced: Vec<Forced>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub code: Code,
    pub message: String,
    pub task: Option<Id>,
    /// The events of the task that are involved.
    pub events: Vec<Id>,
}

/// A transition that has skipped its guards on purpose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Forced {
    pub task: Id,
    pub event: Id,
    pub at: u64,
    pub by: String,
    pub from: String,
    pub to: String,
    pub reason: String,
}

/// Stable names, described in `docs/cli.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Code {
    // Errors
    FileInvalid,
    WorkflowStructure,
    WorkflowMissing,
    StateUndefined,
    ReferenceMissing,
    ContractInvalid,
    DependencyCycle,
    PrevMissing,
    PrevCycle,
    FromMismatch,
    Conflict,
    GuardNotMet,
    EvidenceInvalid,
    CommitMissing,
    RerunFailed,
    // Warnings. `CommitMissing` is one too if the link is superseded.
    ClockSkew,
    ContractMissing,
    DependencyReopened,
    DependencyNotDone,
    NotAllowedToday,
    NotFullyVerifiable,
    UncommittedChanges,
    PmNotInGit,
    RepoUnavailable,
    RemoteMismatch,
}

impl Report {
    fn error(&mut self, code: Code, message: impl Into<String>) {
        self.errors.push(Finding::new(code, message));
    }

    fn warning(&mut self, code: Code, message: impl Into<String>) {
        self.warnings.push(Finding::new(code, message));
    }

    fn task_error(&mut self, task: Id, events: &[Id], code: Code, message: impl Into<String>) {
        self.errors
            .push(Finding::new(code, message).of(task, events));
    }

    fn task_warning(&mut self, task: Id, events: &[Id], code: Code, message: impl Into<String>) {
        self.warnings
            .push(Finding::new(code, message).of(task, events));
    }
}

impl Finding {
    fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            task: None,
            events: Vec::new(),
        }
    }

    fn of(mut self, task: Id, events: &[Id]) -> Self {
        self.task = Some(task);
        self.events = events.to_vec();
        self
    }
}

/// Fails only if tests cannot be run again or the user interrupts them. All
/// problems of the repository are part of the report.
pub fn verify(pm: &PmRepo, options: Options) -> Result<Report, RunError> {
    let snapshot = pm.load();
    let projection = Projection::new(&snapshot);
    let mut report = Report::default();

    for problem in &snapshot.problems {
        report.error(Code::FileInvalid, problem.to_string());
    }
    for workflow in snapshot.workflows.values() {
        structure::check(workflow, &mut report);
    }
    check_references(pm, &snapshot, &mut report);
    for cycle in &projection.dependency_cycles {
        let message = format!("tasks depend on each other: {}", join(cycle));
        report.error(Code::DependencyCycle, message);
    }
    check_states(&snapshot, &projection, &mut report);
    for record in snapshot.tasks.values() {
        history::check(record, &snapshot, &projection, &mut report);
    }
    check_working_tree(pm, &mut report);
    repos::check(pm, &snapshot, &projection, options.repos, &mut report);
    if options.rerun {
        rerun(pm, &snapshot, &projection, &mut report)?;
    }
    Ok(report)
}

fn check_references(pm: &PmRepo, snapshot: &Snapshot, report: &mut Report) {
    for story in snapshot.stories.values() {
        if let Some(milestone) = story.milestone
            && !snapshot.milestones.contains_key(&milestone)
        {
            let message = format!("story {}: milestone {milestone} does not exist", story.id);
            report.error(Code::ReferenceMissing, message);
        }
    }
    let repos = match pm.repos() {
        Ok(repos) => Some(repos.repos),
        Err(error) => {
            report.error(Code::FileInvalid, error.to_string());
            None
        }
    };
    for (id, record) in &snapshot.tasks {
        let task = &record.task;
        let mut missing = |what: String| {
            let message = format!("{what} does not exist");
            report.task_error(*id, &[], Code::ReferenceMissing, message);
        };
        if !snapshot.stories.contains_key(&task.story) {
            missing(format!("story {}", task.story));
        }
        for dependency in &task.depends_on {
            if !snapshot.tasks.contains_key(dependency) {
                missing(format!("dependency {dependency}"));
            }
        }
        if repos
            .as_ref()
            .is_some_and(|repos| !repos.contains_key(&task.repo))
        {
            missing(format!("repository '{}'", task.repo));
        }
        check_contracts(pm, task, report);
    }
}

fn check_contracts(pm: &PmRepo, task: &Task, report: &mut Report) {
    for contract in &task.contracts {
        match resolve_contract(pm.root(), contract) {
            Ok(_) => {}
            // Often the first task of a story is about to write it.
            Err(ContractError::Io { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                let message = format!("contract '{contract}' does not exist (yet)");
                report.task_warning(task.id, &[], Code::ContractMissing, message);
            }
            Err(error) => {
                report.task_error(task.id, &[], Code::ContractInvalid, error.to_string());
            }
        }
    }
}

fn check_states(snapshot: &Snapshot, projection: &Projection, report: &mut Report) {
    for (id, derived) in &projection.tasks {
        let Some(record) = snapshot.tasks.get(id) else {
            continue;
        };
        let kind = &record.task.kind;
        match (snapshot.workflows.contains_key(kind), &derived.state) {
            (false, _) => {
                let message = format!("there is no valid workflow '{kind}'");
                report.task_error(*id, &[], Code::WorkflowMissing, message);
            }
            (true, Some(state)) if derived.category.is_none() => {
                let message = format!("state '{state}' is not defined in workflow '{kind}'");
                report.task_error(*id, &derived.chain.heads, Code::StateUndefined, message);
            }
            _ => {}
        }
        if derived.category == Some(Category::Active) {
            // Missing dependencies are reported as missing references.
            let unmet = derived.unmet_dependencies.iter().copied();
            let unmet: Vec<Id> = unmet
                .filter(|dependency| snapshot.tasks.contains_key(dependency))
                .collect();
            if !unmet.is_empty() {
                let message = format!(
                    "the task is active, but these dependencies are not completed: {}",
                    join(&unmet)
                );
                report.task_warning(*id, &[], Code::DependencyReopened, message);
            }
        }
    }
}

fn check_working_tree(pm: &PmRepo, report: &mut Report) {
    match git::has_changes(pm.root()) {
        Some(false) => {}
        Some(true) => report.warning(
            Code::UncommittedChanges,
            "the PM repository has uncommitted changes",
        ),
        None => report.warning(
            Code::PmNotInGit,
            "the PM repository is not in a git repository",
        ),
    }
}

/// Repeats the tests whose recorded result is `pass`, without recording the new
/// one. Cancelled tasks make no claims any more.
fn rerun(
    pm: &PmRepo,
    snapshot: &Snapshot,
    projection: &Projection,
    report: &mut Report,
) -> Result<(), RunError> {
    let interrupt = Interrupt::on_signals()?;
    for (id, derived) in &projection.tasks {
        let (Some(record), Some(commit)) = (snapshot.tasks.get(id), &derived.current_commit) else {
            continue;
        };
        if derived.category == Some(Category::Cancelled) {
            continue;
        }
        let tests = record.task.tests.iter().zip(&derived.tests);
        let passed: Vec<_> = tests
            .filter(|(_, state)| state.status == TestStatus::Pass)
            .map(|(test, _)| test.clone())
            .collect();
        if passed.is_empty() {
            continue;
        }
        // Without the repository there is nothing to run.
        if let Err(error) = CodeRepos::new(pm).open(&record.task.repo) {
            let message = format!("cannot run the tests again: {error}");
            report.task_warning(*id, &[], Code::RepoUnavailable, message);
            continue;
        }
        let job = Job {
            pm,
            task: &record.task,
            commit,
        };
        for (test, result, exit_code) in try_tests(job, &passed, &interrupt)? {
            let result = TestStatus::from(result);
            if result != TestStatus::Pass {
                // There is none after a timeout, for example.
                let exit_code = exit_code.map_or_else(
                    || "no exit code".to_owned(),
                    |exit_code| format!("exit code {exit_code}"),
                );
                let message = format!(
                    "test '{test}' had passed, but now the result is: {result} ({exit_code})"
                );
                report.task_error(*id, &[], Code::RerunFailed, message);
            }
        }
    }
    Ok(())
}

fn join(ids: &[Id]) -> String {
    let ids: Vec<String> = ids.iter().map(Id::to_string).collect();
    ids.join(", ")
}
