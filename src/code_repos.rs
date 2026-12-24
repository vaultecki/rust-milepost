//! Finds the local checkouts of the registered code repositories.

use std::path::PathBuf;

use crate::git::{CodeRepo, GitError};
use crate::store::{PmRepo, StoreError};
use crate::workflow::{CommitGraph, CommitGraphError};

#[derive(Debug, thiserror::Error)]
pub enum CodeRepoError {
    #[error("no local path for repository '{0}'; set it with: milepost repo path {0} <path>")]
    NoPath(String),
    #[error("repository '{alias}': {source}")]
    Git { alias: String, source: GitError },
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Opens code repositories by their alias.
#[derive(Debug, Clone, Copy)]
pub struct CodeRepos<'a> {
    pm: &'a PmRepo,
}

impl<'a> CodeRepos<'a> {
    pub fn new(pm: &'a PmRepo) -> Self {
        Self { pm }
    }

    pub fn open(&self, alias: &str) -> Result<CodeRepo, CodeRepoError> {
        let path = self.path(alias)?;
        CodeRepo::open(path).map_err(|source| git_error(alias, source))
    }

    /// Relative paths are relative to the PM repository (section 8.2).
    fn path(&self, alias: &str) -> Result<PathBuf, CodeRepoError> {
        match self.pm.local_config()?.paths.get(alias) {
            Some(path) => Ok(self.pm.root().join(path)),
            None => Err(CodeRepoError::NoPath(alias.to_owned())),
        }
    }
}

pub(crate) fn git_error(alias: &str, source: GitError) -> CodeRepoError {
    CodeRepoError::Git {
        alias: alias.to_owned(),
        source,
    }
}

impl CommitGraph for CodeRepos<'_> {
    fn is_ancestor(
        &self,
        repo: &str,
        ancestor: &str,
        descendant: &str,
    ) -> Result<bool, CommitGraphError> {
        self.open(repo)
            .and_then(|code| {
                code.is_ancestor(ancestor, descendant)
                    .map_err(|source| git_error(repo, source))
            })
            .map_err(|error| CommitGraphError(error.to_string()))
    }

    fn is_shallow(&self, repo: &str) -> bool {
        self.open(repo).is_ok_and(|code| code.is_shallow())
    }
}
