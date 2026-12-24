use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{MARKER_FILE, PmRepo, StoreError, create_parent, to_bytes, write};
use crate::model::{Marker, SCHEMA_VERSION};

/// The workflows every new PM repository starts with (section 9.1).
const WORKFLOWS: [(&str, &str); 3] = [
    (
        "code.json",
        include_str!("../../templates/workflows/code.json"),
    ),
    (
        "test.json",
        include_str!("../../templates/workflows/test.json"),
    ),
    (
        "doc.json",
        include_str!("../../templates/workflows/doc.json"),
    ),
];

const IGNORED: [&str; 2] = [".milepost/", "*.tmp"];

#[derive(Debug, thiserror::Error)]
pub enum InitError {
    #[error("{} is already a PM repository", .0.display())]
    AlreadyInitialized(PathBuf),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl PmRepo {
    /// Turns `root` into a PM repository. Files that exist already are kept;
    /// `.gitignore` only gets the missing lines.
    pub fn init(root: &Path, name: &str) -> Result<Self, InitError> {
        let marker_path = root.join(MARKER_FILE);
        if marker_path.symlink_metadata().is_ok() {
            return Err(InitError::AlreadyInitialized(root.to_owned()));
        }
        let marker = Marker {
            schema: SCHEMA_VERSION,
            name: name.to_owned(),
        };
        let marker_bytes = to_bytes(&marker_path, &marker)?;

        for (file, content) in WORKFLOWS {
            let path = root.join("workflows").join(file);
            create_parent(&path)?;
            create_new(&path, content.as_bytes())?;
        }
        extend_gitignore(&root.join(".gitignore"))?;
        // Written last, so that an interrupted `init` can simply be repeated.
        if !create_new(&marker_path, &marker_bytes)? {
            return Err(InitError::AlreadyInitialized(root.to_owned()));
        }
        Ok(Self::open(root)?)
    }
}

/// Returns false if the file exists already.
fn create_new(path: &Path, bytes: &[u8]) -> Result<bool, StoreError> {
    match write::publish_new(path, bytes) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(source) => Err(StoreError::Write {
            path: path.to_owned(),
            source,
        }),
    }
}

fn extend_gitignore(path: &Path) -> Result<(), StoreError> {
    let mut content = match fs::read(path) {
        Ok(content) => content,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(source) => {
            return Err(StoreError::Read {
                path: path.to_owned(),
                source,
            });
        }
    };
    let missing: Vec<&str> = IGNORED
        .into_iter()
        .filter(|wanted| {
            let mut lines = content.split(|byte| *byte == b'\n');
            !lines.any(|line| line.trim_ascii() == wanted.as_bytes())
        })
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    if !content.is_empty() && !content.ends_with(b"\n") {
        content.push(b'\n');
    }
    for line in missing {
        content.extend_from_slice(line.as_bytes());
        content.push(b'\n');
    }
    write::replace(path, &content).map_err(|source| StoreError::Write {
        path: path.to_owned(),
        source,
    })
}
