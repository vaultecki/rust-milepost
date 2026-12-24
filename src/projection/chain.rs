use std::collections::{BTreeMap, BTreeSet};

use super::cycles;
use crate::model::{Event, EventKind, Id, Transition};

/// The graph that the transitions of a task form through `prev` (section 9.2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chain {
    /// Transitions no other transition builds on, the newest one last.
    pub heads: Vec<Id>,
    /// What each of the `heads` did, in the same order.
    pub head_moves: Vec<HeadMove>,
    /// What the next transition has to use as its `prev`.
    pub next_prev: Vec<Id>,
    /// References to transitions that do not exist in this task.
    pub missing_prev: Vec<MissingPrev>,
    pub cycles: Vec<Vec<Id>>,
    /// Target state of the newest head; `None` without any transition.
    pub(super) state: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MissingPrev {
    pub event: Id,
    pub prev: Id,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadMove {
    pub from: String,
    pub to: String,
    pub forced: bool,
}

impl HeadMove {
    fn new(transition: &Transition) -> Self {
        Self {
            from: transition.from.clone(),
            to: transition.to.clone(),
            forced: transition.forced,
        }
    }
}

impl Chain {
    pub(super) fn new(events: &[Event]) -> Self {
        let mut transitions: Vec<_> = events
            .iter()
            .filter_map(|event| match &event.kind {
                EventKind::Transition(transition) => Some((event.sort_key(), transition)),
                _ => None,
            })
            .collect();
        transitions.sort_by_key(|(key, _)| *key);

        let graph: BTreeMap<Id, &[Id]> = transitions
            .iter()
            .map(|((_, id), transition)| (*id, transition.prev.as_slice()))
            .collect();
        let referenced: BTreeSet<Id> = graph.values().copied().flatten().copied().collect();
        let (heads, head_moves): (Vec<Id>, Vec<HeadMove>) = transitions
            .iter()
            .filter(|((_, id), _)| !referenced.contains(id))
            .map(|((_, id), transition)| (*id, HeadMove::new(transition)))
            .unzip();

        // Only a manipulated chain has transitions but no head: all of them
        // lead into a cycle. The newest transition then stands in for the head,
        // so that the next move leads out of the cycle.
        let newest = transitions
            .iter()
            .rev()
            .find(|((_, id), _)| heads.is_empty() || !referenced.contains(id));
        let next_prev = if heads.is_empty() {
            newest.map(|((_, id), _)| *id).into_iter().collect()
        } else {
            heads.clone()
        };

        Self {
            state: newest.map(|(_, transition)| transition.to.clone()),
            heads,
            head_moves,
            next_prev,
            missing_prev: transitions
                .iter()
                .flat_map(|((_, event), transition)| {
                    let missing = transition
                        .prev
                        .iter()
                        .filter(|prev| !graph.contains_key(prev));
                    missing.map(|prev| MissingPrev {
                        event: *event,
                        prev: *prev,
                    })
                })
                .collect(),
            cycles: cycles::find(&graph),
        }
    }

    /// Parallel transitions that the next move has to resolve.
    pub fn is_conflict(&self) -> bool {
        self.heads.len() > 1
    }
}
