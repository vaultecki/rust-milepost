//! The only place that calls the git command line (section 13).

use std::path::Path;
use std::process::{Command, Stdio};

/// Whether `dir` belongs to the working tree of a git repository.
pub(crate) fn is_work_tree(dir: &Path) -> bool {
    run(dir, &["rev-parse", "--is-inside-work-tree"]).is_some_and(|answer| answer == "true")
}

/// `git config user.name` as seen from `dir`. `None` if it is not set or git is
/// not available.
pub(crate) fn user_name(dir: &Path) -> Option<String> {
    run(dir, &["config", "user.name"]).filter(|name| !name.is_empty())
}

/// The trimmed output, or `None` if git fails or is not available.
fn run(dir: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| text.trim().to_owned())
}
