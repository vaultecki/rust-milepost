//! The only place that calls the git command line (section 13).

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::model::LinkKind;

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("cannot run git: {0}")]
    Unavailable(#[from] io::Error),
    #[error("{} is not a usable git repository: {message}", path.display())]
    NotARepository { path: PathBuf, message: String },
    #[error("commit '{0}' not found, please fetch or push it")]
    CommitNotFound(String),
    #[error("branch '{0}' not found; {hint}", hint = remote_hint(.0))]
    BranchNotFound(String),
    #[error("tag '{0}' not found, or it does not point to a commit")]
    TagNotFound(String),
    #[error("git failed: {0}")]
    Failed(String),
}

fn remote_hint(branch: &str) -> String {
    let name = branch.strip_prefix("origin/").unwrap_or(branch);
    format!("if it only exists on the remote, run 'git fetch' and use 'origin/{name}'")
}

/// A local checkout (or bare clone) of a code repository.
#[derive(Debug)]
pub struct CodeRepo {
    path: PathBuf,
}

impl CodeRepo {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, GitError> {
        let path = path.into();
        let output = git(&path, &["rev-parse", "--git-dir"])?;
        if output.status.success() {
            Ok(Self { path })
        } else {
            let message = error_text(&output);
            Err(GitError::NotARepository { path, message })
        }
    }

    /// The full hash of the commit that a link refers to right now.
    pub fn resolve(&self, kind: LinkKind, value: &str) -> Result<String, GitError> {
        match kind {
            LinkKind::Commit if value == "HEAD" => self
                .peel(value)?
                .ok_or_else(|| GitError::CommitNotFound(value.to_owned())),
            LinkKind::Commit => self.commit(value),
            // Remote-tracking branches have to be named with their remote.
            LinkKind::Branch => match self.reference(&format!("refs/heads/{value}"))? {
                Some(commit) => Ok(commit),
                None => self
                    .reference(&format!("refs/remotes/{value}"))?
                    .ok_or_else(|| GitError::BranchNotFound(value.to_owned())),
            },
            LinkKind::Release => self
                .reference(&format!("refs/tags/{value}"))?
                .ok_or_else(|| GitError::TagNotFound(value.to_owned())),
        }
    }

    /// Whether `descendant` contains `ancestor`. A commit contains itself.
    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool, GitError> {
        let (ancestor, descendant) = (self.commit(ancestor)?, self.commit(descendant)?);
        let output = self.git(&["merge-base", "--is-ancestor", &ancestor, &descendant])?;
        match output.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(GitError::Failed(error_text(&output))),
        }
    }

    /// Checks out `commit` in `path`, which has to be missing or empty.
    pub fn add_worktree(&self, path: &Path, commit: &str) -> Result<(), GitError> {
        self.worktree(&["add", "--detach"], &[path.as_os_str(), commit.as_ref()])?;
        Ok(())
    }

    pub fn remove_worktree(&self, path: &Path) -> Result<(), GitError> {
        self.worktree(&["remove", "--force"], &[path.as_os_str()])?;
        Ok(())
    }

    /// Forgets worktrees whose directory is gone.
    pub fn prune_worktrees(&self) -> Result<(), GitError> {
        self.worktree(&["prune"], &[])?;
        Ok(())
    }

    /// The directories of all worktrees, including the main one.
    #[cfg(unix)]
    pub fn worktrees(&self) -> Result<Vec<PathBuf>, GitError> {
        use std::os::unix::ffi::OsStrExt;

        let output = self.worktree(&["list", "--porcelain"], &[])?;
        let lines = output.stdout.split(|byte| *byte == b'\n');
        Ok(lines
            .filter_map(|line| line.strip_prefix(b"worktree "))
            .map(|path| PathBuf::from(OsStr::from_bytes(path)))
            .collect())
    }

    fn worktree(&self, args: &[&str], operands: &[&OsStr]) -> Result<Output, GitError> {
        let mut all: Vec<&OsStr> = vec!["worktree".as_ref()];
        all.extend(args.iter().map(OsStr::new));
        all.extend(operands);
        let output = git(&self.path, &all)?;
        if output.status.success() {
            Ok(output)
        } else {
            Err(GitError::Failed(error_text(&output)))
        }
    }

    /// Whether there are changes that `HEAD` does not contain. False if there is
    /// no working tree.
    pub fn is_dirty(&self) -> bool {
        self.git(&["status", "--porcelain"])
            .is_ok_and(|output| output.status.success() && !output.stdout.is_empty())
    }

    /// The URLs of all remotes as configured.
    pub fn remote_urls(&self) -> Result<Vec<String>, GitError> {
        let output = self.git(&["config", "-z", "--get-regexp", r"^remote\..*\.url$"])?;
        // git fails if there is no match.
        Ok(String::from_utf8_lossy(&output.stdout)
            .split('\0')
            .filter_map(|entry| entry.split_once('\n'))
            .map(|(_, url)| url.to_owned())
            .collect())
    }

    /// Whether older commits are missing.
    pub fn is_shallow(&self) -> bool {
        self.git(&["rev-parse", "--is-shallow-repository"])
            .is_ok_and(|output| output.status.success() && stdout_text(&output) == "true")
    }

    /// Resolves a possibly abbreviated hash, but no other revision syntax.
    fn commit(&self, hash: &str) -> Result<String, GitError> {
        let not_found = || GitError::CommitNotFound(hash.to_owned());
        if hash.is_empty() || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(not_found());
        }
        self.peel(hash)?
            // A branch or tag may look like an abbreviated hash.
            .filter(|full| full.starts_with(&hash.to_ascii_lowercase()))
            .ok_or_else(not_found)
    }

    /// Resolves a full reference name literally, so that `main~1` or a tag with
    /// the name of a branch cannot be mistaken for the branch.
    fn reference(&self, name: &str) -> Result<Option<String>, GitError> {
        let output = self.git(&["show-ref", "--verify", "--hash", name])?;
        if !output.status.success() {
            return Ok(None);
        }
        self.peel(&stdout_text(&output))
    }

    /// Follows an annotated tag to its commit.
    fn peel(&self, object: &str) -> Result<Option<String>, GitError> {
        let revision = format!("{object}^{{commit}}");
        let output = self.git(&["rev-parse", "--verify", "--quiet", &revision])?;
        Ok(output.status.success().then(|| stdout_text(&output)))
    }

    fn git(&self, args: &[&str]) -> io::Result<Output> {
        git(&self.path, args)
    }
}

/// Whether `dir` belongs to the working tree of a git repository.
pub(crate) fn is_work_tree(dir: &Path) -> bool {
    git(dir, &["rev-parse", "--is-inside-work-tree"])
        .is_ok_and(|output| output.status.success() && stdout_text(&output) == "true")
}

/// Whether something in `dir` or below differs from the last commit. `None` if
/// it is not in a git repository.
pub(crate) fn has_changes(dir: &Path) -> Option<bool> {
    let args = [
        "status",
        "--porcelain",
        "--untracked-files=normal",
        "--",
        ".",
    ];
    let output = git(dir, &args).ok()?;
    output.status.success().then_some(!output.stdout.is_empty())
}

/// `git config user.name` as seen from `dir`. `None` if it is not set or git is
/// not available.
pub(crate) fn user_name(dir: &Path) -> Option<String> {
    let output = git(dir, &["config", "user.name"]).ok()?;
    let name = stdout_text(&output);
    (output.status.success() && !name.is_empty()).then_some(name)
}

/// Variables that git sets for hooks and aliases. They take precedence over the
/// directory and would redirect every call to another repository.
pub(crate) const REPOSITORY_VARIABLES: [&str; 8] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
];

fn git(dir: &Path, args: &[impl AsRef<OsStr>]) -> io::Result<Output> {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).args(args);
    for variable in REPOSITORY_VARIABLES {
        command.env_remove(variable);
    }
    command
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .output()
}

fn stdout_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn error_text(output: &Output) -> String {
    let text = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    text.trim_start_matches("fatal: ").to_owned()
}
