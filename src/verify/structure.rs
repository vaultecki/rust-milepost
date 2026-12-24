use std::collections::BTreeSet;

use super::{Code, Report};
use crate::model::{Final, Workflow};
use crate::workflow::rule_between;

/// Whether the workflow makes sense as a whole. That its parts are valid has
/// been checked when it was read.
pub(super) fn check(workflow: &Workflow, report: &mut Report) {
    let mut error = |message: String| {
        let message = format!("workflow '{}': {message}", workflow.kind);
        report.error(Code::WorkflowStructure, message);
    };

    let reachable = closure(
        [workflow.initial.as_str()],
        |from, to| rule_between(workflow, from, to, false).is_some(),
        workflow,
    );
    let finals = workflow
        .states
        .iter()
        .filter(|(_, state)| state.final_.is_some())
        .map(|(name, _)| name.as_str());
    // Followed backwards from the final states.
    let finishing = closure(
        finals,
        |to, from| rule_between(workflow, from, to, false).is_some(),
        workflow,
    );

    for state in workflow.states.keys() {
        if !reachable.contains(state.as_str()) {
            error(format!("state '{state}' cannot be reached"));
        }
        if !finishing.contains(state.as_str()) {
            error(format!("no final state can be reached from '{state}'"));
        }
    }
    let mut states = workflow.states.values();
    if !states.any(|state| state.final_ == Some(Final::Success)) {
        error("there is no state with final \"success\"".to_owned());
    }
}

/// All states that can be reached from `start` over `connected` pairs.
fn closure<'a>(
    start: impl IntoIterator<Item = &'a str>,
    connected: impl Fn(&str, &str) -> bool,
    workflow: &'a Workflow,
) -> BTreeSet<&'a str> {
    let mut open: Vec<&str> = start.into_iter().collect();
    let mut found: BTreeSet<&str> = open.iter().copied().collect();
    while let Some(state) = open.pop() {
        for next in workflow.states.keys() {
            if connected(state, next) && found.insert(next) {
                open.push(next);
            }
        }
    }
    found
}
