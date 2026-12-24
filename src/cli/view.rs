//! Describes stored and derived state for programs (JSON) and people (text).

use std::fmt::Write;

use serde::Serialize;
use serde_json::{Value, json};

use crate::model::{Event, EventKind, Id, LinkKind, TestResult};
use crate::output::Output;
use crate::projection::{Projection, TaskProjection};
use crate::runner::Run;
use crate::store::{Snapshot, TaskRecord};
use crate::verify::Report;

/// The stored fields of a task, story or milestone, plus the derived ones.
pub(super) fn entity(snapshot: &Snapshot, projection: &Projection, id: Id) -> Option<Value> {
    if let (Some(record), Some(derived)) = (snapshot.tasks.get(&id), projection.tasks.get(&id)) {
        let derived = json!({
            "state": derived.state,
            "category": derived.category,
            "conflict": derived.chain.is_conflict(),
            "current_commit": derived.current_commit,
            "unmet_dependencies": derived.unmet_dependencies,
            "test_status": derived.tests,
        });
        return Some(merge(&record.task, derived));
    }
    if let (Some(story), Some(status)) = (snapshot.stories.get(&id), projection.stories.get(&id)) {
        return Some(merge(story, json!({ "status": status })));
    }
    let milestone = snapshot.milestones.get(&id)?;
    let status = projection.milestones.get(&id)?;
    Some(merge(milestone, json!({ "status": status })))
}

pub(super) fn entities(snapshot: &Snapshot, projection: &Projection, ids: &[Id]) -> Vec<Value> {
    ids.iter()
        .filter_map(|id| entity(snapshot, projection, *id))
        .collect()
}

fn merge(stored: &impl Serialize, derived: Value) -> Value {
    let mut value = json!(stored);
    if let (Some(all), Value::Object(derived)) = (value.as_object_mut(), derived) {
        all.extend(derived);
    }
    value
}

/// One line per entry: id, state, title.
pub(super) fn rows(snapshot: &Snapshot, projection: &Projection, ids: &[Id]) -> String {
    let rows: Vec<(Id, String, &str)> = ids
        .iter()
        .filter_map(|id| {
            let (state, title) = summary(snapshot, projection, *id)?;
            Some((*id, state, title))
        })
        .collect();
    let width = rows
        .iter()
        .map(|(_, state, _)| state.chars().count())
        .max()
        .unwrap_or(0);
    let mut text = String::new();
    for (id, state, title) in rows {
        let _ = writeln!(text, "{id}  {state:width$}  {}", line(title));
    }
    text
}

fn summary<'a>(
    snapshot: &'a Snapshot,
    projection: &Projection,
    id: Id,
) -> Option<(String, &'a str)> {
    if let Some(record) = snapshot.tasks.get(&id) {
        return Some((task_state(projection.tasks.get(&id)?), &record.task.title));
    }
    let (status, title) = if let Some(story) = snapshot.stories.get(&id) {
        (projection.stories.get(&id)?, &story.title)
    } else {
        let milestone = snapshot.milestones.get(&id)?;
        (projection.milestones.get(&id)?, &milestone.title)
    };
    Some((status.to_string(), title))
}

fn task_state(derived: &TaskProjection) -> String {
    let state = line(derived.state.as_deref().unwrap_or("unknown"));
    if derived.chain.is_conflict() {
        format!("{state} (conflict)")
    } else {
        state
    }
}

pub(super) fn show(snapshot: &Snapshot, projection: &Projection, id: Id) -> Option<Output> {
    let entity = entity(snapshot, projection, id)?;
    let (state, title) = summary(snapshot, projection, id)?;
    let mut text = format!("{}\n\nId:      {id}\nState:   {state}\n", line(title));

    if let Some(record) = snapshot.tasks.get(&id) {
        let derived = projection.tasks.get(&id)?;
        show_task(&mut text, record, derived);
        let chain = &derived.chain;
        let missing = chain.missing_prev.iter();
        let missing: Vec<_> = missing
            .map(|missing| json!({ "event": missing.event, "prev": missing.prev }))
            .collect();
        let data = json!({
            "task": entity,
            "chain": { "heads": chain.heads, "missing_prev": missing, "cycles": chain.cycles },
            "events": record.events,
        });
        return Some(Output { data, text });
    }

    let is_story = snapshot.stories.contains_key(&id);
    let (kind, children_kind, description, children): (_, _, _, Vec<Id>) = if is_story {
        let tasks = snapshot.tasks.iter();
        let tasks = tasks.filter(|(_, record)| record.task.story == id);
        let description = &snapshot.stories.get(&id)?.description;
        (
            "story",
            "tasks",
            description,
            tasks.map(|(id, _)| *id).collect(),
        )
    } else {
        let stories = snapshot.stories.iter();
        let stories = stories.filter(|(_, story)| story.milestone == Some(id));
        let description = &snapshot.milestones.get(&id)?.description;
        (
            "milestone",
            "stories",
            description,
            stories.map(|(id, _)| *id).collect(),
        )
    };
    show_block(&mut text, "Description", description);
    show_block(
        &mut text,
        children_kind,
        &rows(snapshot, projection, &children),
    );
    let data = json!({
        kind: entity,
        children_kind: entities(snapshot, projection, &children),
    });
    Some(Output { data, text })
}

fn show_task(text: &mut String, record: &TaskRecord, derived: &TaskProjection) {
    let task = &record.task;
    let _ = writeln!(text, "Type:    {}", line(&task.kind));
    let _ = writeln!(text, "Story:   {}", task.story);
    let _ = writeln!(text, "Repo:    {}", line(&task.repo));
    if let Some(commit) = &derived.current_commit {
        let _ = writeln!(text, "Commit:  {}", line(commit));
    }
    let dependencies: String = task
        .depends_on
        .iter()
        .map(|id| {
            let unmet = derived.unmet_dependencies.contains(id);
            format!("{id}{}\n", if unmet { " (not completed)" } else { "" })
        })
        .collect();
    let tests = task.tests.iter().zip(&derived.tests);
    let tests: String = tests
        .map(|(test, state)| {
            let (id, cmd) = (line(&test.id), line(&test.cmd));
            format!("{id} ({}): {cmd}\n", state.status)
        })
        .collect();
    let contracts = task.contracts.iter();
    let contracts: String = contracts.map(|path| line(path) + "\n").collect();
    let events: String = record.events.iter().map(event_line).collect();
    show_block(text, "Description", &task.description);
    show_block(text, "Depends on", &dependencies);
    show_block(text, "Contracts", &contracts);
    show_block(text, "Tests", &tests);
    show_block(text, "Events (time in Unix seconds)", &events);
}

/// An indented block, or nothing if there is no content.
fn show_block(text: &mut String, title: &str, content: &str) {
    if content.trim().is_empty() {
        return;
    }
    let _ = writeln!(text, "\n{title}:");
    for content_line in content.lines() {
        let _ = writeln!(text, "  {}", line(content_line));
    }
}

fn event_line(event: &Event) -> String {
    let what = match &event.kind {
        EventKind::Transition(transition) => {
            let forced = match &transition.reason {
                Some(reason) if transition.forced => format!(" (forced: {reason})"),
                _ => String::new(),
            };
            format!("{} -> {}{forced}", transition.from, transition.to)
        }
        EventKind::Comment(comment) => format!("comment: {}", comment.text),
        EventKind::Link(link) => {
            let kind = match link.kind {
                LinkKind::Commit => "commit",
                LinkKind::Branch => "branch",
                LinkKind::Release => "release",
            };
            format!("linked {kind} {} at {}", link.value, link.commit)
        }
        EventKind::TestRun(run) => {
            let result = result_name(run.result);
            format!("test {}: {result} at {}", run.test, run.commit)
        }
    };
    format!("{}  {}  {}\n", event.at, line(&event.by), line(&what))
}

fn result_name(result: TestResult) -> &'static str {
    match result {
        TestResult::Pass => "pass",
        TestResult::Fail => "fail",
        TestResult::Timeout => "timeout",
        TestResult::Error => "error",
    }
}

pub(super) fn runs(runs: &[Run]) -> Value {
    runs.iter()
        .map(|run| {
            let log = run.log.as_ref().map(|path| path.to_string_lossy());
            json!({ "event": run.event, "log": log })
        })
        .collect()
}

/// One line per run, with the place to look at if it has not passed.
pub(super) fn run_lines(runs: &[Run]) -> String {
    let mut text = String::new();
    for run in runs {
        let EventKind::TestRun(result) = &run.event.kind else {
            continue;
        };
        let name = result_name(result.result);
        let _ = write!(
            text,
            "{name:7}  {}  ({} s)",
            line(&result.test),
            result.duration
        );
        if let Some(message) = &result.message {
            let _ = write!(text, "  {}", line(message));
        }
        if let (true, Some(log)) = (result.result != TestResult::Pass, &run.log) {
            let _ = write!(text, "  {}", log.display());
        }
        text.push('\n');
    }
    text
}

pub(super) fn report(report: &Report) -> String {
    let mut text = String::new();
    for (severity, findings) in [("error", &report.errors), ("warning", &report.warnings)] {
        for finding in findings {
            let _ = write!(text, "{severity}: ");
            if let Some(task) = finding.task {
                let _ = write!(text, "task {task}: ");
            }
            let _ = writeln!(text, "{}", line(&finding.message));
        }
    }
    for forced in &report.forced {
        let _ = writeln!(
            text,
            "forced: task {}: {} -> {} by {}: {}",
            forced.task,
            line(&forced.from),
            line(&forced.to),
            line(&forced.by),
            line(&forced.reason)
        );
    }
    let _ = writeln!(
        text,
        "{} error(s), {} warning(s), {} forced transition(s)",
        report.errors.len(),
        report.warnings.len(),
        report.forced.len()
    );
    text
}

/// Keeps text from other people on one line and free of terminal sequences.
pub(super) fn line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
