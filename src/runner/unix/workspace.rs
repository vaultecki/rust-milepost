//! Temporary directories of a test run (sections 10.1 and 10.2).
//!
//! A run with the id `<uuid>` uses three entries in the temporary directory:
//! the worktree `milepost-<uuid>`, `milepost-<uuid>.contracts` and
//! `milepost-<uuid>.lock`. The lock is held as long as the run is alive. The
//! operating system releases it even after a crash, which tells leftovers from
//! runs that are still going on in parallel.

use std::ffi::OsString;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use crate::git::CodeRepo;
use crate::model::{ContractFile, Id};
use crate::output::warn;

const PREFIX: &str = "milepost-";

/// Removes everything when dropped.
pub(super) struct Workspace<'a> {
    code: &'a CodeRepo,
    worktree: PathBuf,
    contracts: PathBuf,
    /// Held until the end; see the module description.
    _lock: File,
}

impl<'a> Workspace<'a> {
    pub fn create(
        code: &'a CodeRepo,
        commit: &str,
        contracts: &[ContractFile],
    ) -> Result<Self, String> {
        let temp = std::path::absolute(std::env::temp_dir())
            .map_err(|error| format!("no temporary directory: {error}"))?;
        let worktree = temp.join(format!("{PREFIX}{}", Id::generate()));
        let lock_path = with_suffix(&worktree, ".lock");
        let lock = create_lock(&lock_path)
            .map_err(|error| format!("cannot create {}: {error}", lock_path.display()))?;
        let workspace = Self {
            code,
            contracts: with_suffix(&worktree, ".contracts"),
            worktree,
            _lock: lock,
        };

        workspace
            .write_contracts(contracts)
            .map_err(|error| format!("cannot provide the contracts: {error}"))?;
        // Created here instead of by git, so that nobody else can look inside.
        private_dir(&workspace.worktree)
            .map_err(|error| format!("cannot create the worktree: {error}"))?;
        code.add_worktree(&workspace.worktree, commit)
            .map_err(|error| format!("cannot create the worktree: {error}"))?;
        Ok(workspace)
    }

    pub fn worktree(&self) -> &Path {
        &self.worktree
    }

    pub fn contracts(&self) -> &Path {
        &self.contracts
    }

    fn write_contracts(&self, contracts: &[ContractFile]) -> io::Result<()> {
        private_dir(&self.contracts)?;
        for contract in contracts {
            let path = self.contracts.join(&contract.path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, &contract.bytes)?;
        }
        Ok(())
    }
}

impl Drop for Workspace<'_> {
    fn drop(&mut self) {
        // git refuses if the test has damaged the worktree. The directory was
        // created by this very run, so it can be deleted directly then.
        if self.code.remove_worktree(&self.worktree).is_err() && self.worktree.exists() {
            remove_dir(&self.worktree);
            let _ = self.code.prune_worktrees();
        }
        remove_dir(&self.contracts);
        let _ = fs::remove_file(with_suffix(&self.worktree, ".lock"));
    }
}

/// Removes worktrees of runs that were killed. Touches only those that git
/// lists, that are named after a run, and whose lock nobody holds.
pub(super) fn remove_leftovers(code: &CodeRepo) {
    if let Err(error) = code.prune_worktrees() {
        warn(format_args!("cannot prune worktrees: {error}"));
    }
    for worktree in code.worktrees().unwrap_or_default() {
        if !is_run(&worktree) {
            continue;
        }
        let lock_path = with_suffix(&worktree, ".lock");
        let Ok(lock) = OpenOptions::new().write(true).open(&lock_path) else {
            continue;
        };
        if lock.try_lock().is_err() {
            continue;
        }
        if let Err(error) = code.remove_worktree(&worktree) {
            if worktree.exists() {
                warn(format_args!(
                    "cannot remove the leftover worktree {}: {error}",
                    worktree.display()
                ));
            }
            continue;
        }
        remove_dir(&with_suffix(&worktree, ".contracts"));
        let _ = fs::remove_file(lock_path);
    }
}

/// The prefix alone could also be the user's own worktree.
fn is_run(worktree: &Path) -> bool {
    worktree
        .file_name()
        .and_then(|name| name.to_str()?.strip_prefix(PREFIX))
        .is_some_and(|id| id.parse::<Id>().is_ok())
}

fn create_lock(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.lock()?;
    Ok(file)
}

fn private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(path)
}

fn remove_dir(path: &Path) {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            warn(format_args!("cannot remove {}: {error}", path.display()));
        }
        _ => {}
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    name.into()
}
