//! Replays the transitions of a task (section 11, "historical check").

use std::collections::BTreeSet;

use super::{Code, Forced, Report, join};
use crate::model::{
    Event, EventKind, Guard, Id, LinkKind, TestResult, TestRun, Transition, TransitionRule,
    Workflow,
};
use crate::projection::{Projection, project_before};
use crate::store::{Snapshot, TaskRecord};
use crate::workflow::rule_between;

pub(super) fn check(
    record: &TaskRecord,
    snapshot: &Snapshot,
    projection: &Projection,
    report: &mut Report,
) {
    let id = record.task.id;
    // The rest would only lead to misleading findings; the unreadable files
    // are reported themselves.
    let Some(derived) = projection
        .tasks
        .get(&id)
        .filter(|_| record.events_complete())
    else {
        return;
    };
    let chain = &derived.chain;
    for missing in &chain.missing_prev {
        let message = format!("previous transition {} does not exist", missing.prev);
        report.task_error(id, &[missing.event], Code::PrevMissing, message);
    }
    for cycle in &chain.cycles {
        let message = "transitions refer to each other in a cycle";
        report.task_error(id, cycle, Code::PrevCycle, message);
    }
    if chain.is_conflict() {
        let message = format!(
            "parallel transitions have to be resolved by the next move: {}",
            join(&chain.heads)
        );
        report.task_error(id, &chain.heads, Code::Conflict, message);
    }

    let workflow = snapshot.workflows.get(&record.task.kind);
    for event in &record.events {
        let EventKind::Transition(transition) = &event.kind else {
            continue;
        };
        let step = Step {
            record,
            snapshot,
            event,
            transition,
        };
        step.check_origin(workflow, report);
        if transition.forced {
            report.forced.push(Forced {
                task: id,
                event: event.id,
                at: event.at,
                by: event.by.clone(),
                from: transition.from.clone(),
                to: transition.to.clone(),
                reason: transition.reason.clone().unwrap_or_default(),
            });
        } else if let Some(workflow) = workflow {
            step.check_rule(workflow, report);
        }
    }
}

/// One transition in the history of a task.
struct Step<'a> {
    record: &'a TaskRecord,
    snapshot: &'a Snapshot,
    event: &'a Event,
    transition: &'a Transition,
}

impl Step<'_> {
    fn error(&self, report: &mut Report, code: Code, message: impl AsRef<str>) {
        let message = self.describe(message.as_ref());
        report.task_error(self.record.task.id, &[self.event.id], code, message);
    }

    fn warning(&self, report: &mut Report, code: Code, message: impl AsRef<str>) {
        let message = self.describe(message.as_ref());
        report.task_warning(self.record.task.id, &[self.event.id], code, message);
    }

    fn describe(&self, message: &str) -> String {
        format!(
            "{} -> {}: {message}",
            self.transition.from, self.transition.to
        )
    }

    fn is_resolution(&self) -> bool {
        self.transition.prev.len() > 1
    }

    /// `from` has to fit the previous transitions (section 8.4).
    fn check_origin(&self, workflow: Option<&Workflow>, report: &mut Report) {
        let Transition { from, to, prev, .. } = self.transition;
        // In the order of time, so the newest one is last.
        let previous: Vec<&Transition> = self
            .record
            .events
            .iter()
            .filter(|event| prev.contains(&event.id))
            .filter_map(|event| match &event.kind {
                EventKind::Transition(transition) => Some(transition),
                _ => None,
            })
            .collect();
        if previous.len() != prev.len() {
            return; // Reported as missing.
        }
        let fits = match previous.as_slice() {
            [] => {
                if let Some(workflow) = workflow.filter(|workflow| workflow.initial != *from) {
                    let message = format!(
                        "the first transition does not start at '{}', the initial state today",
                        workflow.initial
                    );
                    self.warning(report, Code::NotAllowedToday, message);
                }
                true
            }
            [.., newest] if self.transition.forced => newest.to == *from,
            [only] => only.to == *from,
            // The state of a head, or what a confirmed head started from.
            heads => heads.iter().any(|head| {
                head.to == *from || (head.to == *to && head.from == *from && !head.forced)
            }),
        };
        if !fits {
            let states: Vec<&str> = previous.iter().map(|p| p.to.as_str()).collect();
            let message = format!("does not fit the previous state: {}", states.join(", "));
            self.error(report, Code::FromMismatch, message);
        }
    }

    fn check_rule(&self, workflow: &Workflow, report: &mut Report) {
        let Transition { from, to, .. } = self.transition;
        let Some(rule) = rule_between(workflow, from, to, self.is_resolution()) else {
            let message = "valid at that time perhaps, but not allowed by today's workflow";
            self.warning(report, Code::NotAllowedToday, message);
            return;
        };
        self.check_guards(rule, workflow, report);
    }

    fn check_guards(&self, rule: &TransitionRule, workflow: &Workflow, report: &mut Report) {
        let key = self.event.sort_key();
        let then = project_before(self.record, Some(workflow), key);
        let commit = then.current_commit.as_deref();
        for guard in &rule.guards {
            match guard {
                Guard::HasCommit => {
                    if commit.is_none() {
                        let message = "has_commit: no commit or branch was linked at that time";
                        self.error(report, Code::GuardNotMet, message);
                    }
                }
                // Whether a release contains the commit needs the code
                // repository, see `repos`.
                Guard::HasRelease => {
                    let released = releases_before(self.record, key).next().is_some();
                    if commit.is_none() || !released {
                        let message =
                            "has_release: no commit or no release was linked at that time";
                        self.error(report, Code::GuardNotMet, message);
                    }
                }
                Guard::DepsDone => self.check_dependencies(report),
                Guard::TestsPass => self.check_evidence(commit, report),
            }
        }
    }

    /// Only a warning, because it compares clocks of different machines.
    fn check_dependencies(&self, report: &mut Report) {
        let dependencies = self.record.task.depends_on.iter().copied();
        let unmet: Vec<Id> = dependencies
            .filter(|dependency| {
                self.snapshot.tasks.get(dependency).is_some_and(|record| {
                    let workflow = self.snapshot.workflows.get(&record.task.kind);
                    !project_before(record, workflow, self.event.sort_key()).succeeded
                })
            })
            .collect();
        if !unmet.is_empty() {
            let message = format!(
                "deps_done: apparently not completed at that time: {}",
                join(&unmet)
            );
            self.warning(report, Code::DependencyNotDone, message);
        }
    }

    fn check_evidence(&self, commit: Option<&str>, report: &mut Report) {
        let evidence = self.transition.evidence.as_deref().unwrap_or_default();
        let mut runs: Vec<&TestRun> = Vec::new();
        for id in evidence {
            let event = self.record.events.iter().find(|event| event.id == *id);
            let run = event
                .filter(|event| event.sort_key() < self.event.sort_key())
                .and_then(|event| match &event.kind {
                    EventKind::TestRun(run) => Some(run),
                    _ => None,
                });
            let problem = match run {
                None => "is no earlier test run of this task",
                Some(run) if run.result != TestResult::Pass => "has not passed",
                Some(run) if Some(run.commit.as_str()) != commit => {
                    "belongs to another commit than the one linked at that time"
                }
                Some(run) => {
                    runs.push(run);
                    continue;
                }
            };
            let message = format!("tests_pass: evidence {id} {problem}");
            self.error(report, Code::EvidenceInvalid, message);
        }
        if runs.len() == evidence.len() {
            self.check_definitions(&runs, report);
        }
    }

    /// Whether the evidence still says something about today's definitions. The
    /// old ones are not reconstructed from the git history.
    fn check_definitions(&self, runs: &[&TestRun], report: &mut Report) {
        let tests = &self.record.task.tests;
        let mut changes = Vec::new();
        let then: BTreeSet<&str> = runs.iter().map(|run| run.test.as_str()).collect();
        let today: BTreeSet<&str> = tests.iter().map(|test| test.id.as_str()).collect();
        if then != today {
            changes.push("the set of tests is a different one".to_owned());
        }
        for run in runs {
            let test = tests.iter().find(|test| test.id == run.test);
            if test.is_some_and(|test| test.hash() != run.test_hash) {
                changes.push(format!("test '{}' has changed", run.test));
            }
        }
        let contracts = self.record.contracts_hash.as_ref();
        if runs.iter().any(|run| Ok(&run.contracts_hash) != contracts) {
            changes.push("the contracts have changed".to_owned());
        }
        if !changes.is_empty() {
            let message = format!("not fully verifiable: {}", changes.join(", "));
            self.warning(report, Code::NotFullyVerifiable, message);
        }
    }
}

/// Commits of the releases linked before the event with the given sort key.
pub(super) fn releases_before(record: &TaskRecord, key: (u64, Id)) -> impl Iterator<Item = &str> {
    record
        .events
        .iter()
        .filter(move |event| event.sort_key() < key)
        .filter_map(|event| match &event.kind {
            EventKind::Link(link) if link.kind == LinkKind::Release => Some(link.commit.as_str()),
            _ => None,
        })
}
