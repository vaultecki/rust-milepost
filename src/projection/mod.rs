//! The only place that computes derived state (section 13). Nothing in here is
//! ever stored, and no other module computes these values itself.

mod chain;
mod cycles;
mod test_status;

use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;

use crate::model::{Event, EventKind, Final, Id, LinkKind, Workflow};
use crate::store::{Snapshot, TaskRecord};

pub use chain::{Chain, HeadMove, MissingPrev};
pub use test_status::{TestProjection, TestStatus};

/// Derived category of a state (section 9.1), and with the same terms the
/// status of stories and milestones (section 9.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Todo,
    Active,
    Done,
    Cancelled,
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Todo => "todo",
            Self::Active => "active",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
        })
    }
}

#[derive(Debug, Clone)]
pub struct TaskProjection {
    /// `None` if it cannot be determined: an event is unreadable, or there are
    /// no transitions yet and the workflow is missing. With several heads it is
    /// the provisional state of the newest one.
    pub state: Option<String>,
    /// `None` if the workflow is missing or does not define the state.
    pub category: Option<Category>,
    /// Whether the state has `final: "success"`, as `deps_done` requires.
    pub succeeded: bool,
    pub chain: Chain,
    /// The commit of the newest commit or branch link.
    pub current_commit: Option<String>,
    /// The state of each test of the task, in the order of the task.
    pub tests: Vec<TestProjection>,
    /// Entries of `depends_on` that are missing or not `succeeded`.
    pub unmet_dependencies: Vec<Id>,
}

/// The derived state of a whole [`Snapshot`].
#[derive(Debug, Clone)]
pub struct Projection {
    pub tasks: BTreeMap<Id, TaskProjection>,
    pub stories: BTreeMap<Id, Category>,
    pub milestones: BTreeMap<Id, Category>,
    /// Groups of tasks that depend on each other.
    pub dependency_cycles: Vec<Vec<Id>>,
}

impl Projection {
    pub fn new(snapshot: &Snapshot) -> Self {
        let mut tasks: BTreeMap<Id, TaskProjection> = snapshot
            .tasks
            .iter()
            .map(|(id, record)| {
                let workflow = snapshot.workflows.get(&record.task.kind);
                (*id, project_task(record, workflow))
            })
            .collect();

        let succeeded: BTreeMap<Id, bool> = tasks
            .iter()
            .map(|(id, task)| (*id, task.succeeded))
            .collect();
        for (id, projection) in &mut tasks {
            projection.unmet_dependencies = snapshot.tasks[id]
                .task
                .depends_on
                .iter()
                .filter(|dependency| succeeded.get(dependency) != Some(&true))
                .copied()
                .collect();
        }

        let stories = aggregate_by_parent(
            snapshot.stories.keys(),
            tasks
                .iter()
                .map(|(id, task)| (Some(snapshot.tasks[id].task.story), task.category)),
        );
        let milestones = aggregate_by_parent(
            snapshot.milestones.keys(),
            stories
                .iter()
                .map(|(id, status)| (snapshot.stories[id].milestone, Some(*status))),
        );
        let dependencies = snapshot
            .tasks
            .iter()
            .map(|(id, record)| (*id, record.task.depends_on.as_slice()))
            .collect();

        Self {
            tasks,
            stories,
            milestones,
            dependency_cycles: cycles::find(&dependencies),
        }
    }
}

/// The task as it was right before the event with the given sort key, judged by
/// today's definitions. Dependencies are not evaluated.
pub fn project_before(
    record: &TaskRecord,
    workflow: Option<&Workflow>,
    key: (u64, Id),
) -> TaskProjection {
    let mut earlier = record.clone();
    earlier.events.retain(|event| event.sort_key() < key);
    project_task(&earlier, workflow)
}

fn project_task(record: &TaskRecord, workflow: Option<&Workflow>) -> TaskProjection {
    let chain = Chain::new(&record.events);
    let state = if !record.events_complete() {
        None
    } else if let Some(state) = &chain.state {
        Some(state.clone())
    } else {
        workflow.map(|workflow| workflow.initial.clone())
    };
    let definition = workflow
        .zip(state.as_deref())
        .and_then(|(workflow, state)| {
            let definition = workflow.states.get(state)?;
            Some((state == workflow.initial, definition.final_))
        });
    let current_commit = record
        .events_complete()
        .then(|| current_commit(&record.events))
        .flatten();

    TaskProjection {
        category: definition.map(|(initial, final_)| match final_ {
            _ if initial => Category::Todo,
            Some(Final::Success) => Category::Done,
            Some(Final::Cancelled) => Category::Cancelled,
            None => Category::Active,
        }),
        succeeded: definition.is_some_and(|(_, final_)| final_ == Some(Final::Success)),
        state,
        chain,
        tests: test_status::project(record, current_commit.as_deref()),
        current_commit,
        unmet_dependencies: Vec::new(),
    }
}

/// Release links do not change the current commit (section 9.3).
fn current_commit(events: &[Event]) -> Option<String> {
    events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Link(link) if link.kind != LinkKind::Release => {
                Some((event.sort_key(), &link.commit))
            }
            _ => None,
        })
        .max()
        .map(|(_, commit)| commit.clone())
}

fn aggregate_by_parent<'a>(
    parents: impl Iterator<Item = &'a Id>,
    children: impl Iterator<Item = (Option<Id>, Option<Category>)>,
) -> BTreeMap<Id, Category> {
    let mut groups: BTreeMap<Id, Vec<Option<Category>>> =
        parents.map(|id| (*id, Vec::new())).collect();
    for (parent, category) in children {
        if let Some(group) = parent.and_then(|parent| groups.get_mut(&parent)) {
            group.push(category);
        }
    }
    groups
        .into_iter()
        .map(|(id, group)| (id, aggregate(&group)))
        .collect()
}

/// The rules of section 9.5. Unknown children fall under "otherwise".
fn aggregate(children: &[Option<Category>]) -> Category {
    // Cancelled children do not count as long as there are others.
    let others: Vec<_> = children
        .iter()
        .filter(|child| **child != Some(Category::Cancelled))
        .collect();
    if others.is_empty() {
        return if children.is_empty() {
            Category::Todo
        } else {
            Category::Cancelled
        };
    }
    let all = |wanted| others.iter().all(|child| **child == Some(wanted));
    if all(Category::Todo) {
        Category::Todo
    } else if all(Category::Done) {
        Category::Done
    } else {
        Category::Active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregation_rules() {
        use Category::*;
        for (children, expected) in [
            (vec![], Todo),
            (vec![Some(Todo), Some(Todo)], Todo),
            (vec![Some(Cancelled), Some(Cancelled)], Cancelled),
            (vec![Some(Done), Some(Done)], Done),
            (vec![Some(Done), Some(Cancelled)], Done),
            (vec![Some(Active)], Active),
            (vec![Some(Todo), Some(Done)], Active),
            (vec![Some(Todo), Some(Cancelled)], Todo),
            (vec![Some(Todo), Some(Done), Some(Cancelled)], Active),
            (vec![Some(Active), Some(Cancelled)], Active),
            (vec![None, Some(Cancelled)], Active),
            (vec![Some(Done), None], Active),
        ] {
            assert_eq!(aggregate(&children), expected, "{children:?}");
        }
    }
}
