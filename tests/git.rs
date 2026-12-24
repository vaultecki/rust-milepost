//! Phase 4: links and releases against real git repositories.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use milepost::git::{CodeRepo, GitError};
use milepost::model::LinkKind::{Branch, Commit, Release};
use serde_json::{Value, json};
use tempfile::TempDir;

/// A PM repository `pm` next to a code repository `code`.
struct World {
    dir: TempDir,
    task: String,
}

fn isolated(program: &str, cwd: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(cwd)
        .env("GIT_CONFIG_GLOBAL", cwd.join("none"))
        .env("GIT_CONFIG_NOSYSTEM", "1");
    for name in ["MILEPOST_PM", "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        command.env_remove(name);
    }
    for role in ["AUTHOR", "COMMITTER"] {
        command
            .env(format!("GIT_{role}_NAME"), "t")
            .env(format!("GIT_{role}_EMAIL"), "t@example.com");
    }
    command
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = isolated("git", cwd).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn commit(repo: &Path) -> String {
    git(repo, &["commit", "-q", "--allow-empty", "-m", "x"]);
    git(repo, &["rev-parse", "HEAD"])
}

impl World {
    fn new() -> Self {
        Self::with_format("sha1")
    }

    fn with_format(format: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for name in ["pm", "code"] {
            fs::create_dir(dir.path().join(name)).unwrap();
        }
        let mut world = Self {
            dir,
            task: String::new(),
        };
        let object_format = format!("--object-format={format}");
        git(&world.code(), &["init", "-q", "-b", "main", &object_format]);
        world.ok(&["init"]);
        world.ok(&["repo", "add", "core", "git@example.com:core.git"]);
        world.ok(&["repo", "path", "core", "../code"]);
        let story = world.ok(&["story", "new", "S"])["story"]["id"].clone();
        let new = [
            "task",
            "new",
            "T",
            "--repo",
            "core",
            "--story",
            story.as_str().unwrap(),
        ];
        world.task = world.ok(&new)["task"]["id"].as_str().unwrap().to_owned();
        world
    }

    fn code(&self) -> PathBuf {
        self.dir.path().join("code")
    }

    fn pm(&self) -> PathBuf {
        self.dir.path().join("pm")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = isolated(env!("CARGO_BIN_EXE_milepost"), &self.pm());
        command.args(["--json", "--as", "t"]).args(args);
        command
    }

    fn run(&self, args: &[&str]) -> (i32, Value) {
        let output = self.command(args).output().unwrap();
        (
            output.status.code().unwrap(),
            serde_json::from_slice(&output.stdout).unwrap(),
        )
    }

    fn ok(&self, args: &[&str]) -> Value {
        let (exit, mut value) = self.run(args);
        assert_eq!(exit, 0, "{args:?}: {value}");
        value["data"].take()
    }

    fn fails(&self, args: &[&str], exit: i32, code: &str) -> Value {
        let (found, mut value) = self.run(args);
        assert_eq!(
            (found, &value["error"]["code"]),
            (exit, &json!(code)),
            "{args:?}: {value}"
        );
        value["error"].take()
    }

    fn link(&self, option: &str, value: &str) -> Value {
        self.ok(&["task", "link", &self.task, option, value])
    }

    fn link_fails(&self, option: &str, value: &str, code: &str) -> Value {
        self.fails(&["task", "link", &self.task, option, value], 6, code)
    }

    fn current_commit(&self) -> Value {
        self.ok(&["show", &self.task])["task"]["current_commit"].clone()
    }

    fn events(&self) -> usize {
        self.ok(&["show", &self.task])["events"]
            .as_array()
            .unwrap()
            .len()
    }

    /// Moves the task to `done`, from where only `has_release` is left.
    fn finish(&self) {
        for state in ["in_progress", "review", "done"] {
            self.ok(&["task", "move", &self.task, state]);
        }
    }
}

// --- links ---

#[test]
fn commits_are_stored_with_their_full_hash() {
    for (format, length) in [("sha1", 40), ("sha256", 64)] {
        let world = World::with_format(format);
        let hash = commit(&world.code());
        assert_eq!(hash.len(), length);
        for given in [&hash, &hash[..10], &hash.to_ascii_uppercase()] {
            let event = world.link("--commit", given)["event"].clone();
            assert_eq!(event["kind"], "commit");
            assert_eq!(
                (&event["value"], &event["commit"]),
                (&json!(hash), &json!(hash))
            );
        }
        world.finish();
        git(&world.code(), &["tag", "v1"]);
        world.link("--release", "v1");
        world.ok(&["task", "move", &world.task, "released"]);
    }
}

#[test]
fn a_link_keeps_its_commit_when_the_branch_or_tag_moves() {
    let world = World::new();
    let first = commit(&world.code());
    git(&world.code(), &["tag", "v1"]);
    let linked = world.link("--branch", "main");
    assert_eq!(
        (&linked["event"]["value"], &linked["event"]["commit"]),
        (&json!("main"), &json!(first))
    );
    assert_eq!(linked["task"]["current_commit"], json!(first));
    world.link("--release", "v1");

    let second = commit(&world.code());
    git(&world.code(), &["tag", "-f", "v1"]);
    assert_eq!(world.current_commit(), json!(first));
    let events = world.ok(&["show", &world.task])["events"].clone();
    assert_eq!(events[1]["commit"], json!(first));

    // Linking again takes over the new state. The release changes nothing.
    assert_eq!(
        world.link("--release", "v1")["event"]["commit"],
        json!(second)
    );
    assert_eq!(world.current_commit(), json!(first));
    world.link("--branch", "main");
    assert_eq!(world.current_commit(), json!(second));
}

#[test]
fn annotated_tags_lead_to_their_commit() {
    let world = World::new();
    let hash = commit(&world.code());
    git(&world.code(), &["tag", "-a", "v1", "-m", "release"]);
    assert_ne!(git(&world.code(), &["rev-parse", "v1"]), hash);
    assert_eq!(
        world.link("--release", "v1")["event"]["commit"],
        json!(hash)
    );
}

#[test]
fn unknown_references_are_refused_without_an_event() {
    let world = World::new();
    let hash = commit(&world.code());
    git(&world.code(), &["branch", "feature"]);
    git(&world.code(), &["tag", "v1"]);
    commit(&world.code());
    // A tag on something that is not a commit.
    let tree = git(&world.code(), &["rev-parse", "HEAD^{tree}"]);
    git(&world.code(), &["tag", "tree", &tree]);
    for (option, value) in [
        ("--commit", "0123456789012345678901234567890123456789"),
        ("--commit", &tree),
        ("--commit", ""),
        // Only hashes and HEAD, no other revisions.
        ("--commit", "HEAD~1"),
        ("--commit", "head"),
        ("--commit", "main"),
        ("--branch", "missing"),
        ("--branch", "v1"),
        ("--branch", "main~1"),
        ("--branch", &hash),
        ("--release", "feature"),
        ("--release", "tree"),
        ("--release", ""),
    ] {
        let error = world.link_fails(option, value, "COMMIT_NOT_FOUND");
        assert_eq!(error["details"], json!({"repo": "core", "value": value}));
    }
    assert_eq!(world.events(), 0);
}

#[test]
fn head_is_stored_as_a_hash_and_mentions_uncommitted_changes() {
    let world = World::new();
    world.link_fails("--commit", "HEAD", "COMMIT_NOT_FOUND");
    let hash = commit(&world.code());
    let link = || {
        let output = world
            .command(&["task", "link", &world.task, "--commit", "HEAD"])
            .output()
            .unwrap();
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        let event = &value["data"]["event"];
        assert_eq!(
            (&event["value"], &event["commit"]),
            (&json!(hash), &json!(hash))
        );
        String::from_utf8(output.stderr).unwrap()
    };
    assert_eq!(link(), "");
    fs::write(world.code().join("new"), "x").unwrap();
    assert!(link().contains("uncommitted changes"));
}

#[test]
fn a_missing_branch_is_explained() {
    let world = World::new();
    for name in ["feature", "origin/feature"] {
        let error = world.link_fails("--branch", name, "COMMIT_NOT_FOUND");
        let message = error["message"].as_str().unwrap();
        assert!(
            message.contains("git fetch") && message.contains("'origin/feature'"),
            "{message}"
        );
    }
}

#[test]
fn names_are_never_confused() {
    let world = World::new();
    let first = commit(&world.code());
    git(&world.code(), &["tag", "same"]);
    let second = commit(&world.code());
    git(&world.code(), &["branch", "same"]);
    // A branch that looks like the abbreviated hash of the first commit.
    git(&world.code(), &["branch", &first[..8]]);

    let repo = CodeRepo::open(world.code()).unwrap();
    assert_eq!(repo.resolve(Branch, "same").unwrap(), second);
    assert_eq!(repo.resolve(Release, "same").unwrap(), first);
    assert!(matches!(
        repo.resolve(Commit, &first[..8]),
        Err(GitError::CommitNotFound(_))
    ));
    assert_eq!(repo.resolve(Commit, &first[..12]).unwrap(), first);
}

#[test]
fn remote_tracking_branches_are_named_with_their_remote() {
    let world = World::new();
    let hash = commit(&world.code());
    git(
        &world.code(),
        &["update-ref", "refs/remotes/origin/feature", &hash],
    );
    assert_eq!(
        world.link("--branch", "origin/feature")["event"]["commit"],
        json!(hash)
    );
    world.link_fails("--branch", "feature", "COMMIT_NOT_FOUND");
}

#[test]
fn exactly_one_target_is_required() {
    let world = World::new();
    world.fails(&["task", "link", &world.task], 2, "USAGE");
    let both = [
        "task",
        "link",
        &world.task,
        "--branch",
        "main",
        "--release",
        "v1",
    ];
    world.fails(&both, 2, "USAGE");
}

// --- finding the code repository ---

#[test]
fn unavailable_repositories() {
    let world = World::new();
    commit(&world.code());
    let config = world.pm().join(".milepost/local.json");

    // Relative paths in the file start at the PM repository.
    let relative = json!({"schema": 1, "paths": {"core": "../code"}});
    fs::write(&config, relative.to_string()).unwrap();
    world.link("--branch", "main");

    fs::rename(world.code(), world.dir.path().join("moved")).unwrap();
    let error = world.link_fails("--branch", "main", "REPO_UNAVAILABLE");
    assert!(error["details"]["path"].as_str().unwrap().ends_with("code"));
    fs::create_dir(world.code()).unwrap();
    world.link_fails("--branch", "main", "REPO_UNAVAILABLE");

    fs::remove_file(&config).unwrap();
    let error = world.link_fails("--branch", "main", "REPO_UNAVAILABLE");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("milepost repo path core"),
        "{error}"
    );

    // Everything that only concerns the PM repository keeps working.
    world.ok(&["task", "comment", &world.task, "x"]);
    world.finish();
}

/// git sets these variables for hooks; they must not redirect the calls.
#[test]
fn inherited_git_variables_do_not_change_the_repository() {
    let world = World::new();
    let hash = commit(&world.code());
    let other = world.dir.path().join("other");
    fs::create_dir(&other).unwrap();
    git(&other, &["init", "-q", "-b", "main"]);
    git(&other, &["commit", "-q", "--allow-empty", "-m", "other"]);
    let output = world
        .command(&["task", "link", &world.task, "--branch", "main"])
        .env("GIT_DIR", other.join(".git"))
        .env("GIT_WORK_TREE", &other)
        .output()
        .unwrap();
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["data"]["event"]["commit"], json!(hash), "{value}");
}

// --- has_release ---

#[test]
fn a_release_must_contain_the_current_commit() {
    let world = World::new();
    commit(&world.code());
    git(&world.code(), &["tag", "before"]);
    let current = commit(&world.code());
    commit(&world.code());
    git(&world.code(), &["tag", "after"]);
    world.link("--commit", &current);
    world.finish();
    let released = ["task", "move", &world.task, "released"];
    let failure = || {
        let error = world.fails(&released, 4, "GUARD_FAILED");
        error["details"]["failures"][0]["message"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    assert!(failure().contains("no release is linked"));
    world.link("--release", "before");
    assert!(failure().contains(&current));
    world.link("--release", "after");
    world.ok(&released);
}

#[test]
fn a_release_on_the_commit_itself_counts_but_not_on_another_branch() {
    let world = World::new();
    commit(&world.code());
    git(&world.code(), &["switch", "-q", "-c", "side"]);
    commit(&world.code());
    git(&world.code(), &["tag", "side-release"]);
    git(&world.code(), &["switch", "-q", "main"]);
    git(
        &world.code(),
        &["commit", "-q", "--allow-empty", "-m", "main"],
    );
    git(&world.code(), &["tag", "exact"]);
    world.link("--branch", "main");
    world.finish();
    world.link("--release", "side-release");
    world.fails(
        &["task", "move", &world.task, "released"],
        4,
        "GUARD_FAILED",
    );
    world.link("--release", "exact");
    world.ok(&["task", "move", &world.task, "released"]);
}

#[test]
fn a_release_cannot_be_checked_without_the_repository() {
    let world = World::new();
    commit(&world.code());
    git(&world.code(), &["tag", "v1"]);
    world.link("--branch", "main");
    world.link("--release", "v1");
    world.finish();
    fs::remove_file(world.pm().join(".milepost/local.json")).unwrap();
    let released = ["task", "move", &world.task, "released"];
    let error = world.fails(&released, 4, "GUARD_FAILED");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("milepost repo path core"),
        "{error}"
    );
    world.ok(&[&released[..], &["--force", "--reason", "x"]].concat());
}

/// The release contains the commit, but the clone does not know.
#[test]
fn a_shallow_clone_is_named_as_a_possible_cause() {
    let world = World::new();
    let first = commit(&world.code());
    commit(&world.code());
    git(&world.code(), &["tag", "v1"]);
    world.link("--commit", &first);
    world.link("--release", "v1");
    world.finish();
    let url = format!("file://{}", world.code().display());
    git(
        world.dir.path(),
        &["clone", "-q", "--depth", "1", &url, "shallow"],
    );
    world.ok(&["repo", "path", "core", "../shallow"]);
    let released = ["task", "move", &world.task, "released"];
    let error = world.fails(&released, 4, "GUARD_FAILED");
    assert!(
        error["message"].as_str().unwrap().contains("shallow clone"),
        "{error}"
    );
    world.ok(&["repo", "path", "core", "../code"]);
    world.ok(&released);
}

/// Values in events are data and must not be interpreted by git.
#[test]
fn manipulated_commits_are_not_interpreted() {
    let world = World::new();
    let hash = commit(&world.code());
    let repo = CodeRepo::open(world.code()).unwrap();
    assert!(repo.is_ancestor(&hash, &hash).unwrap());
    for bad in ["--all", "HEAD", "main", ""] {
        assert!(
            matches!(
                repo.is_ancestor(bad, &hash),
                Err(GitError::CommitNotFound(_))
            ),
            "{bad}"
        );
        assert!(
            matches!(
                repo.is_ancestor(&hash, bad),
                Err(GitError::CommitNotFound(_))
            ),
            "{bad}"
        );
    }
}
