//! Reading and writing the files of a PM repository.

mod contracts;
mod discover;
mod init;
mod load;
mod prefix;
mod write;

use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};

use crate::model::{
    Event, FileFormat, FormatError, Id, LocalConfig, Marker, Milestone, Repos, Story, Task, parse,
};

pub use contracts::{ContractError, read_contracts, resolve_contract};
pub use discover::{MARKER_FILE, PM_ENV_VAR, PmNotFound, find_pm_root};
pub use init::InitError;
pub use load::{Snapshot, TaskRecord};
pub use prefix::{PrefixError, resolve_prefix};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("cannot read {}: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("cannot write {}: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },
    #[error("{}: {source}", path.display())]
    Format { path: PathBuf, source: FormatError },
    /// A value was refused before anything was written.
    #[error("invalid value for {}: {source}", path.display())]
    Rejected { path: PathBuf, source: FormatError },
    #[error("{}: {field} is '{found}', but the file's location requires '{expected}'", path.display())]
    LocationMismatch {
        path: PathBuf,
        field: &'static str,
        expected: String,
        found: String,
    },
    #[error("{}: the name is not a lower-case, hyphenated UUIDv7", path.display())]
    UnexpectedName { path: PathBuf },
    #[error("{} already exists; events are never overwritten", path.display())]
    EventExists { path: PathBuf },
    #[error("task {0} does not exist")]
    TaskNotFound(Id),
}

impl StoreError {
    /// The file or directory that caused the error.
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Read { path, .. }
            | Self::Write { path, .. }
            | Self::Format { path, .. }
            | Self::Rejected { path, .. }
            | Self::LocationMismatch { path, .. }
            | Self::UnexpectedName { path }
            | Self::EventExists { path } => Some(path),
            Self::TaskNotFound(_) => None,
        }
    }
}

/// An opened PM repository. Always reads the working tree, not the last commit.
#[derive(Debug, Clone)]
pub struct PmRepo {
    root: PathBuf,
    marker: Marker,
}

impl PmRepo {
    /// Opens the repository at `root`, see [`find_pm_root`].
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, StoreError> {
        let root = root.into();
        let marker = read(&root.join(MARKER_FILE))?;
        Ok(Self { root, marker })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn name(&self) -> &str {
        &self.marker.name
    }

    /// A missing `repos.json` means that no repository is registered yet.
    pub fn repos(&self) -> Result<Repos, StoreError> {
        read_or_default(&self.repos_path())
    }

    /// A missing `.milepost/local.json` means default settings.
    pub fn local_config(&self) -> Result<LocalConfig, StoreError> {
        read_or_default(&self.local_config_path())
    }

    /// Registers a code repository. Returns false if the alias exists already.
    pub fn add_repo(&self, alias: &str, url: &str) -> Result<bool, StoreError> {
        if self.repos()?.repos.contains_key(alias) {
            return Ok(false);
        }
        set_entry::<Repos>(&self.repos_path(), "repos", alias, url)?;
        Ok(true)
    }

    /// Sets or replaces the local checkout of a code repository.
    pub fn set_local_path(&self, alias: &str, path: &str) -> Result<(), StoreError> {
        set_entry::<LocalConfig>(&self.local_config_path(), "paths", alias, path)
    }

    pub fn write_milestone(&self, milestone: &Milestone) -> Result<(), StoreError> {
        write(&self.milestone_path(milestone.id), milestone)
    }

    pub fn write_story(&self, story: &Story) -> Result<(), StoreError> {
        write(&self.story_path(story.id), story)
    }

    pub fn write_task(&self, task: &Task) -> Result<(), StoreError> {
        write(&self.task_path(task.id), task)
    }

    /// Publishes a new event. Existing events are never overwritten.
    pub fn append_event(&self, task: Id, event: &Event) -> Result<(), StoreError> {
        if !self.task_path(task).is_file() {
            return Err(StoreError::TaskNotFound(task));
        }
        let path = self.events_dir(task).join(format!("{}.json", event.id));
        let bytes = to_bytes(&path, event)?;
        create_parent(&path)?;
        write::publish_new(&path, &bytes).map_err(|source| {
            if source.kind() == io::ErrorKind::AlreadyExists {
                StoreError::EventExists { path }
            } else {
                StoreError::Write { path, source }
            }
        })
    }

    fn repos_path(&self) -> PathBuf {
        self.root.join("repos.json")
    }

    fn local_config_path(&self) -> PathBuf {
        self.root.join(".milepost").join("local.json")
    }

    fn milestone_path(&self, id: Id) -> PathBuf {
        self.entity_path("milestones", id, "milestone.json")
    }

    fn story_path(&self, id: Id) -> PathBuf {
        self.entity_path("stories", id, "story.json")
    }

    fn task_path(&self, id: Id) -> PathBuf {
        self.entity_path("tasks", id, "task.json")
    }

    fn entity_path(&self, dir: &str, id: Id, file: &str) -> PathBuf {
        self.root.join(dir).join(id.to_string()).join(file)
    }

    fn events_dir(&self, task: Id) -> PathBuf {
        self.root
            .join("tasks")
            .join(task.to_string())
            .join("events")
    }
}

fn read<T: FileFormat>(path: &Path) -> Result<T, StoreError> {
    let bytes = std::fs::read(path).map_err(|source| StoreError::Read {
        path: path.to_owned(),
        source,
    })?;
    parse(&bytes).map_err(|source| StoreError::Format {
        path: path.to_owned(),
        source,
    })
}

fn read_or_default<T: FileFormat + Default>(path: &Path) -> Result<T, StoreError> {
    match read(path) {
        Err(StoreError::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
            Ok(T::default())
        }
        result => result,
    }
}

/// Sets `<section>.<key>` in a file. Works on the JSON document instead of the
/// model, so that unknown fields survive.
fn set_entry<T: FileFormat + Default + Serialize>(
    path: &Path,
    section: &str,
    key: &str,
    value: &str,
) -> Result<(), StoreError> {
    // Reports a broken file before changing it.
    let current: T = read_or_default(path)?;
    let mut document = match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => serde_json::to_value(current),
        Err(source) => {
            return Err(StoreError::Read {
                path: path.to_owned(),
                source,
            });
        }
    }
    .map_err(|error| StoreError::Read {
        path: path.to_owned(),
        source: error.into(),
    })?;
    if let Some(document) = document.as_object_mut()
        && let Some(entries) = document
            .entry(section)
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
    {
        entries.insert(key.to_owned(), value.into());
    }
    write_bytes(path, &to_checked_bytes::<T>(path, &document)?)
}

fn write<T: FileFormat + Serialize>(path: &Path, value: &T) -> Result<(), StoreError> {
    write_bytes(path, &to_bytes(path, value)?)
}

fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    create_parent(path)?;
    write::replace(path, bytes).map_err(|source| StoreError::Write {
        path: path.to_owned(),
        source,
    })
}

fn to_bytes<T: FileFormat + Serialize>(path: &Path, value: &T) -> Result<Vec<u8>, StoreError> {
    to_checked_bytes::<T>(path, value)
}

/// Serializes `value` and makes sure that it can be read back as `T`, so that
/// no invalid file is ever written.
fn to_checked_bytes<T: FileFormat>(
    path: &Path,
    value: &impl Serialize,
) -> Result<Vec<u8>, StoreError> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|error| StoreError::Write {
        path: path.to_owned(),
        source: error.into(),
    })?;
    bytes.push(b'\n');
    parse::<T>(&bytes).map_err(|source| StoreError::Rejected {
        path: path.to_owned(),
        source,
    })?;
    Ok(bytes)
}

fn create_parent(path: &Path) -> Result<(), StoreError> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    std::fs::create_dir_all(parent).map_err(|source| StoreError::Write {
        path: parent.to_owned(),
        source,
    })
}
