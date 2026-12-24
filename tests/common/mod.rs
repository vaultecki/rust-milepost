//! A PM repository with a real code repository, used through the program.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use tempfile::TempDir;

/// A PM repository `pm` next to a code repository `code`.
pub struct World {
    pub dir: TempDir,
    pub task: String,
}

pub fn isolated(program: &str, cwd: &Path) -> Command {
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

pub fn git(cwd: &Path, args: &[&str]) -> String {
    let output = isolated("git", cwd).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

pub fn commit(repo: &Path) -> String {
    git(repo, &["commit", "-q", "--allow-empty", "-m", "x"]);
    git(repo, &["rev-parse", "HEAD"])
}

impl World {
    pub fn new() -> Self {
        Self::with_format("sha1")
    }

    pub fn with_format(format: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for name in ["pm", "code", "tmp"] {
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

    pub fn code(&self) -> PathBuf {
        self.dir.path().join("code")
    }

    pub fn pm(&self) -> PathBuf {
        self.dir.path().join("pm")
    }

    /// Where the program puts its temporary files.
    pub fn tmp(&self) -> PathBuf {
        self.dir.path().join("tmp")
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = isolated(env!("CARGO_BIN_EXE_milepost"), &self.pm());
        command
            .env("TMPDIR", self.tmp())
            .args(["--json", "--as", "t"])
            .args(args);
        command
    }

    pub fn run(&self, args: &[&str]) -> (i32, Value) {
        let output = self.command(args).output().unwrap();
        (
            output.status.code().unwrap(),
            serde_json::from_slice(&output.stdout).unwrap(),
        )
    }

    pub fn ok(&self, args: &[&str]) -> Value {
        let (exit, mut value) = self.run(args);
        assert_eq!(exit, 0, "{args:?}: {value}");
        value["data"].take()
    }

    pub fn fails(&self, args: &[&str], exit: i32, code: &str) -> Value {
        let (found, mut value) = self.run(args);
        assert_eq!(
            (found, &value["error"]["code"]),
            (exit, &json!(code)),
            "{args:?}: {value}"
        );
        value["error"].take()
    }

    pub fn link(&self, option: &str, value: &str) -> Value {
        self.ok(&["task", "link", &self.task, option, value])
    }

    pub fn link_fails(&self, option: &str, value: &str, code: &str) -> Value {
        self.fails(&["task", "link", &self.task, option, value], 6, code)
    }

    pub fn current_commit(&self) -> Value {
        self.ok(&["show", &self.task])["task"]["current_commit"].clone()
    }

    pub fn events(&self) -> usize {
        self.ok(&["show", &self.task])["events"]
            .as_array()
            .unwrap()
            .len()
    }

    /// Moves the task to `done`, from where only `has_release` is left.
    pub fn finish(&self) {
        for state in ["in_progress", "review", "done"] {
            self.ok(&["task", "move", &self.task, state]);
        }
    }
}
