use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub const MARKER_FILE: &str = "milepost.json";
pub const PM_ENV_VAR: &str = "MILEPOST_PM";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PmNotFound {
    #[error("{} given by {origin} is not a PM repository: it contains no {MARKER_FILE}", path.display())]
    NoMarker { path: PathBuf, origin: &'static str },
    #[error(
        "no {MARKER_FILE} found in {} or any parent directory; use --pm <path> or set {PM_ENV_VAR}",
        start.display()
    )]
    NotInParents { start: PathBuf },
}

/// Finds the root of the PM repository (section 6). `option` is the value of
/// `--pm`, `env` the value of [`PM_ENV_VAR`]. A location that is given
/// explicitly must be the root itself; there is no fallback to later steps.
pub fn find_pm_root(
    option: Option<&Path>,
    env: Option<&OsStr>,
    cwd: &Path,
) -> Result<PathBuf, PmNotFound> {
    let explicit = match (option, env.filter(|value| !value.is_empty())) {
        (Some(path), _) => Some((path, "--pm")),
        (None, Some(path)) => Some((Path::new(path), PM_ENV_VAR)),
        (None, None) => None,
    };
    if let Some((path, origin)) = explicit {
        let path = cwd.join(path);
        return if has_marker(&path) {
            Ok(path)
        } else {
            Err(PmNotFound::NoMarker { path, origin })
        };
    }
    cwd.ancestors()
        .find(|dir| has_marker(dir))
        .map(Path::to_owned)
        .ok_or_else(|| PmNotFound::NotInParents {
            start: cwd.to_owned(),
        })
}

fn has_marker(dir: &Path) -> bool {
    dir.join(MARKER_FILE).is_file()
}
