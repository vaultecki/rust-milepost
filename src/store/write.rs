//! Crash-safe file creation (section 7).

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::model::Id;

/// Atomically creates or replaces `path`.
pub(super) fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = TempFile::create(path, bytes)?;
    fs::rename(&temp.0, path)?;
    sync_parent(path)
}

/// Creates `path` with the complete content, or fails with `AlreadyExists`.
pub(super) fn publish_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    publish_new_with(path, bytes, |from, to| fs::hard_link(from, to))
}

fn publish_new_with(
    path: &Path,
    bytes: &[u8],
    hard_link: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    let temp = TempFile::create(path, bytes)?;
    match hard_link(&temp.0, path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(error),
        // File systems report missing hard link support in different ways
        // (EPERM, ENOTSUP, ENOSYS, ...). Falling back on every other error is
        // safe, because exclusive creation cannot overwrite anything either.
        Err(_) => create_exclusively(path, bytes)?,
    }
    drop(temp);
    sync_parent(path)
}

/// Creates a file that must not exist yet, and removes it if writing fails.
fn create_exclusively(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

#[cfg(unix)]
fn sync_parent(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(parent) => fs::File::open(parent)?.sync_all(),
        None => Ok(()),
    }
}

/// Directories cannot be opened as files elsewhere.
#[cfg(not(unix))]
fn sync_parent(_: &Path) -> io::Result<()> {
    Ok(())
}

/// A complete, synced file next to its target, removed when dropped. After a
/// crash it stays behind as `*.tmp`, which readers and git ignore.
struct TempFile(PathBuf);

impl TempFile {
    fn create(target: &Path, bytes: &[u8]) -> io::Result<Self> {
        let path = target.with_extension(format!("{}.tmp", Id::generate()));
        create_exclusively(&path, bytes)?;
        Ok(Self(path))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        // Already gone after a rename; otherwise a leftover is harmless.
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn no_hard_links(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    #[test]
    fn replace_creates_and_overwrites_without_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        replace(&path, b"one").unwrap();
        replace(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(names(dir.path()), ["a.json"]);
    }

    #[test]
    fn failed_replace_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        fs::create_dir(&path).unwrap();
        assert!(replace(&path, b"one").is_err());
        assert_eq!(names(dir.path()), ["a.json"]);
    }

    #[test]
    fn publish_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        publish_new(&path, b"one").unwrap();
        for result in [
            publish_new(&path, b"two"),
            publish_new_with(&path, b"two", no_hard_links),
        ] {
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        }
        assert_eq!(fs::read(&path).unwrap(), b"one");
        assert_eq!(names(dir.path()), ["a.json"]);
    }

    #[test]
    fn publish_works_without_hard_links() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        publish_new_with(&path, b"one", no_hard_links).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"one");
        assert_eq!(names(dir.path()), ["a.json"]);
    }

    #[test]
    fn concurrent_publishing_has_exactly_one_winner() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        let winners = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8u8)
                .map(|n| {
                    scope.spawn({
                        let path = &path;
                        move || publish_new(path, &[n; 4096]).is_ok()
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .filter(|won| *won)
                .count()
        });
        assert_eq!(winners, 1);
        let content = fs::read(&path).unwrap();
        assert_eq!(content, vec![content[0]; 4096]);
        assert_eq!(names(dir.path()), ["a.json"]);
    }
}
