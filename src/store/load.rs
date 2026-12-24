use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use super::{PmRepo, StoreError, read, read_contracts};
use crate::model::{Event, FileFormat, Id, Milestone, Story, Task, Workflow, contracts_hash};

/// Everything stored in a PM repository at one point in time.
///
/// Loading never fails as a whole: broken files end up in `problems`, so that
/// they can all be reported and the rest stays usable.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub workflows: BTreeMap<String, Workflow>,
    pub milestones: BTreeMap<Id, Milestone>,
    pub stories: BTreeMap<Id, Story>,
    pub tasks: BTreeMap<Id, TaskRecord>,
    pub problems: Vec<StoreError>,
}

#[derive(Debug, Clone)]
pub struct TaskRecord {
    pub task: Task,
    /// Sorted by `(at, id)`.
    pub events: Vec<Event>,
    /// Events that could not be read. Unless this is empty, nothing reliable
    /// can be derived from the remaining events.
    pub unreadable_events: Vec<PathBuf>,
    /// Hash of the contracts as they are now, `Ok(None)` without contracts. An
    /// unreadable contract is no problem of the repository, since a task may
    /// refer to one that is yet to be written.
    pub contracts_hash: Result<Option<String>, String>,
}

impl TaskRecord {
    pub fn new(task: Task, mut events: Vec<Event>) -> Self {
        events.sort_by_key(Event::sort_key);
        Self {
            task,
            events,
            unreadable_events: Vec::new(),
            contracts_hash: Ok(None),
        }
    }

    pub fn events_complete(&self) -> bool {
        self.unreadable_events.is_empty()
    }
}

impl PmRepo {
    pub fn load(&self) -> Snapshot {
        let mut problems = Vec::new();
        let workflows = self.load_workflows(&mut problems);
        let milestones = self.load_entities(
            "milestones",
            "milestone.json",
            |m: &Milestone| m.id,
            &mut problems,
        );
        let stories = self.load_entities("stories", "story.json", |s: &Story| s.id, &mut problems);
        let tasks = self
            .load_entities("tasks", "task.json", |t: &Task| t.id, &mut problems)
            .into_iter()
            .map(|(id, task)| (id, self.load_events(task, &mut problems)))
            .collect();
        Snapshot {
            workflows,
            milestones,
            stories,
            tasks,
            problems,
        }
    }

    fn load_workflows(&self, problems: &mut Vec<StoreError>) -> BTreeMap<String, Workflow> {
        let mut workflows = BTreeMap::new();
        for (path, name) in json_files(&self.root().join("workflows"), problems) {
            let result = read(&path).and_then(|workflow: Workflow| {
                check_location(&path, "/type", &name, &workflow.kind)?;
                Ok(workflow)
            });
            match result {
                Ok(workflow) => {
                    workflows.insert(name, workflow);
                }
                Err(problem) => problems.push(problem),
            }
        }
        workflows
    }

    /// Loads `<dir>/<uuid>/<file>` for every directory in `<dir>`.
    fn load_entities<T: FileFormat>(
        &self,
        dir: &str,
        file: &str,
        id_of: impl Fn(&T) -> Id,
        problems: &mut Vec<StoreError>,
    ) -> BTreeMap<Id, T> {
        let mut entities = BTreeMap::new();
        for (path, name) in entries(&self.root().join(dir), problems) {
            if !path.is_dir() {
                continue;
            }
            let Ok(id) = name.parse::<Id>() else {
                problems.push(StoreError::UnexpectedName { path });
                continue;
            };
            let path = path.join(file);
            let result = read(&path).and_then(|entity: T| {
                check_location(&path, "/id", &name, &id_of(&entity).to_string())?;
                Ok(entity)
            });
            match result {
                Ok(entity) => {
                    entities.insert(id, entity);
                }
                Err(problem) => problems.push(problem),
            }
        }
        entities
    }

    fn load_events(&self, task: Task, problems: &mut Vec<StoreError>) -> TaskRecord {
        let problems_before = problems.len();
        let mut events = Vec::new();
        for (path, name) in json_files(&self.events_dir(task.id), problems) {
            if name.parse::<Id>().is_err() {
                problems.push(StoreError::UnexpectedName { path });
                continue;
            }
            let result = read(&path).and_then(|event: Event| {
                check_location(&path, "/id", &name, &event.id.to_string())?;
                Ok(event)
            });
            match result {
                Ok(event) => events.push(event),
                Err(problem) => problems.push(problem),
            }
        }
        let contracts = read_contracts(self.root(), &task.contracts);
        let mut record = TaskRecord::new(task, events);
        record.contracts_hash = contracts
            .map(|files| contracts_hash(&files))
            .map_err(|error| error.to_string());
        record.unreadable_events = problems[problems_before..]
            .iter()
            .filter_map(|problem| problem.path().map(Path::to_owned))
            .collect();
        record
    }
}

fn check_location(
    path: &Path,
    field: &'static str,
    expected: &str,
    found: &str,
) -> Result<(), StoreError> {
    if expected == found {
        Ok(())
    } else {
        Err(StoreError::LocationMismatch {
            path: path.to_owned(),
            field,
            expected: expected.to_owned(),
            found: found.to_owned(),
        })
    }
}

/// The `*.json` files in `dir` with their names without the extension. This
/// skips temporary files of interrupted writes.
fn json_files(dir: &Path, problems: &mut Vec<StoreError>) -> Vec<(PathBuf, String)> {
    entries(dir, problems)
        .into_iter()
        .filter_map(|(path, name)| {
            let stem = name.strip_suffix(".json")?.to_owned();
            Some((path, stem))
        })
        .collect()
}

/// The entries of `dir` except hidden ones, sorted by name. A missing directory
/// is empty, because git does not store empty directories.
fn entries(dir: &Path, problems: &mut Vec<StoreError>) -> Vec<(PathBuf, String)> {
    let result = std::fs::read_dir(dir).and_then(|entries| entries.collect::<io::Result<Vec<_>>>());
    let mut entries: Vec<(PathBuf, String)> = match result {
        Ok(entries) => entries
            .into_iter()
            .map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                (entry.path(), name)
            })
            .filter(|(_, name)| !name.starts_with('.'))
            .collect(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(source) => {
            problems.push(StoreError::Read {
                path: dir.to_owned(),
                source,
            });
            Vec::new()
        }
    };
    entries.sort();
    entries
}
