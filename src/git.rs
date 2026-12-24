//! The only place that calls the git command line (section 13).

use std::path::Path;
use std::process::{Command, Stdio};

/// `git config user.name` as seen from `dir`. `None` if it is not set or git is
/// not available.
pub(crate) fn user_name(dir: &Path) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["config", "user.name"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let name = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !name.is_empty()).then_some(name)
}
