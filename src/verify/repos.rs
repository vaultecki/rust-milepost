//! Checks that need the code repositories.

use std::collections::{BTreeMap, BTreeSet};

use super::history::releases_before;
use super::{Code, Report};
use crate::code_repos::CodeRepos;
use crate::git::{CodeRepo, GitError};
use crate::model::{EventKind, Guard, LinkKind};
use crate::projection::project_before;
use crate::store::{PmRepo, Snapshot, TaskRecord};
use crate::workflow::rule_between;

pub(super) fn check(pm: &PmRepo, snapshot: &Snapshot, links: bool, report: &mut Report) {
    let config = match pm.local_config() {
        Ok(config) => config,
        Err(error) => {
            report.error(Code::FileInvalid, error.to_string());
            return;
        }
    };
    // Unreadable registrations have been reported already.
    let registered = pm.repos().unwrap_or_default().repos;

    let mut aliases: BTreeSet<&str> = config.paths.keys().map(String::as_str).collect();
    if links {
        aliases.extend(snapshot.tasks.values().map(|r| r.task.repo.as_str()));
    }
    let mut repos = BTreeMap::new();
    for alias in aliases {
        match CodeRepos::new(pm).open(alias) {
            Ok(repo) => {
                repos.insert(alias, repo);
            }
            Err(error) => report.warning(Code::RepoUnavailable, error.to_string()),
        }
    }

    for (alias, repo) in &repos {
        if let Some(url) = registered.get(*alias) {
            check_remote(alias, repo, url, report);
        }
    }
    if links {
        for record in snapshot.tasks.values() {
            if let Some(repo) = repos.get(record.task.repo.as_str()) {
                check_links(record, repo, report);
                check_releases(record, snapshot, repo, report);
            }
        }
    }
}

/// The URLs of the remotes are not printed, since they may contain passwords.
fn check_remote(alias: &str, repo: &CodeRepo, url: &str, report: &mut Report) {
    match repo.remote_urls() {
        Ok(urls)
            if urls
                .iter()
                .any(|found| normalized(found) == normalized(url)) => {}
        Ok(_) => {
            let message = format!("repository '{alias}': no remote of the local path is {url}");
            report.warning(Code::RemoteMismatch, message);
        }
        Err(error) => {
            let message = format!("repository '{alias}': {error}");
            report.warning(Code::RepoUnavailable, message);
        }
    }
}

fn normalized(url: &str) -> &str {
    let url = url.trim_end_matches('/');
    url.strip_suffix(".git")
        .unwrap_or(url)
        .trim_end_matches('/')
}

fn check_links(record: &TaskRecord, repo: &CodeRepo, report: &mut Report) {
    let id = record.task.id;
    for event in &record.events {
        let EventKind::Link(link) = &event.kind else {
            continue;
        };
        let mut wanted = vec![(LinkKind::Commit, &link.commit)];
        if link.kind == LinkKind::Release {
            wanted.push((LinkKind::Release, &link.value));
        }
        for (kind, value) in wanted {
            match repo.resolve(kind, value) {
                Ok(_) => {}
                Err(GitError::CommitNotFound(_) | GitError::TagNotFound(_)) => {
                    let what = if kind == LinkKind::Commit {
                        "commit"
                    } else {
                        "tag"
                    };
                    let message = format!(
                        "linked {what} '{value}' does not exist in repository '{}'",
                        record.task.repo
                    );
                    report.task_error(id, &[event.id], Code::CommitMissing, message);
                }
                Err(error) => {
                    let message = error.to_string();
                    report.task_warning(id, &[event.id], Code::RepoUnavailable, message);
                }
            }
        }
    }
}

/// The part of `has_release` that `history` cannot check.
fn check_releases(record: &TaskRecord, snapshot: &Snapshot, repo: &CodeRepo, report: &mut Report) {
    let Some(workflow) = snapshot.workflows.get(&record.task.kind) else {
        return;
    };
    if !record.events_complete() {
        return;
    }
    for event in &record.events {
        let EventKind::Transition(transition) = &event.kind else {
            continue;
        };
        let resolving = transition.prev.len() > 1;
        let rule = rule_between(workflow, &transition.from, &transition.to, resolving);
        let guarded = rule.is_some_and(|rule| rule.guards.contains(&Guard::HasRelease));
        if transition.forced || !guarded {
            continue;
        }
        let key = event.sort_key();
        let Some(commit) = project_before(record, Some(workflow), key).current_commit else {
            continue; // Reported by `history`, like missing releases.
        };
        let answers: Vec<_> = releases_before(record, key)
            .map(|release| repo.is_ancestor(&commit, release))
            .collect();
        // Commits that do not exist are reported by `check_links`.
        if answers.is_empty() || !answers.iter().all(|answer| matches!(answer, Ok(false))) {
            continue;
        }
        let (id, events) = (record.task.id, [event.id]);
        let message = format!("has_release: no linked release contained commit {commit}");
        if repo.is_shallow() {
            let message = format!("{message}, or the shallow clone does not know");
            report.task_warning(id, &events, Code::NotFullyVerifiable, message);
        } else {
            report.task_error(id, &events, Code::GuardNotMet, message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::normalized;

    #[test]
    fn urls_are_compared_without_their_ending() {
        for url in ["git@x:a", "git@x:a.git", "git@x:a/", "git@x:a.git/"] {
            assert_eq!(normalized(url), "git@x:a", "{url}");
        }
        assert_ne!(normalized("git@x:a"), normalized("git@x:b"));
    }
}
