//! Phase 3: the command line as scripts and agents see it (section 12).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};
use tempfile::TempDir;

struct Cli {
    dir: TempDir,
}

/// An isolated call: neither the user's settings nor a PM repository leak in.
fn milepost(cwd: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_milepost"));
    command
        .current_dir(cwd)
        .env_remove("MILEPOST_PM")
        .env("GIT_CONFIG_GLOBAL", cwd.join("no-git-config"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS");
    command
}

/// Checks everything that holds for each call with `--json`.
fn read_json(output: &Output) -> Value {
    let stdout = std::str::from_utf8(&output.stdout).unwrap();
    assert!(!stdout.contains('\u{1b}'), "{stdout}");
    let value: Value = serde_json::from_str(stdout)
        .unwrap_or_else(|error| panic!("{error}: {stdout:?} {output:?}"));
    assert_eq!(value["ok"], json!(output.status.success()));
    if !output.status.success() {
        assert!(value["error"]["code"].is_string() && value["error"]["message"].is_string());
        assert!(value["error"]["details"].is_object());
    }
    value
}

impl Cli {
    /// A PM repository with a registered code repository `core`.
    fn new() -> Self {
        let cli = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        cli.ok(&["init"]);
        cli.ok(&["repo", "add", "core", "git@example.com:core.git"]);
        cli
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn run(&self, args: &[&str]) -> Output {
        milepost(self.root())
            .args(["--json", "--as", "tester"])
            .args(args)
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> Value {
        let output = self.run(args);
        let mut value = read_json(&output);
        assert!(output.status.success(), "{args:?}: {value}");
        value["data"].take()
    }

    /// Returns the error after checking its code and the exit code.
    fn fails(&self, args: &[&str], exit: i32, code: &str) -> Value {
        let output = self.run(args);
        let mut value = read_json(&output);
        assert_eq!(
            (output.status.code(), &value["error"]["code"]),
            (Some(exit), &json!(code)),
            "{args:?}: {value}"
        );
        value["error"].take()
    }

    fn text(&self, args: &[&str]) -> String {
        let output = milepost(self.root()).args(args).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn story(&self) -> String {
        id(&self.ok(&["story", "new", "Feature A"])["story"])
    }

    fn task(&self, story: &str, extra: &[&str]) -> String {
        let args = [
            "task", "new", "Build it", "--story", story, "--repo", "core",
        ];
        id(&self.ok(&[&args, extra].concat())["task"])
    }

    fn write(&self, path: &str, content: &str) {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// Adds an event file directly, like a git merge would.
    fn put_event(&self, task: &str, id: &str, extra: Value) {
        let mut event = json!({"schema": 1, "id": id, "at": 1, "by": "other"});
        event
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        self.write(
            &format!("tasks/{task}/events/{id}.json"),
            &event.to_string(),
        );
    }

    fn put_link(&self, task: &str) {
        let link = json!({"type": "link", "kind": "commit", "value": "c1", "commit": "c1"});
        self.put_event(task, "0193a5d0-7d4e-7b8a-9a0e-000000000001", link);
    }
}

fn id(entity: &Value) -> String {
    entity["id"].as_str().unwrap().to_owned()
}

// --- init, version, usage ---

#[test]
fn init_creates_the_repository_and_refuses_to_repeat() {
    let cli = Cli::new();
    for file in [
        "milepost.json",
        ".gitignore",
        "workflows/code.json",
        "workflows/test.json",
        "workflows/doc.json",
    ] {
        assert!(cli.root().join(file).is_file(), "{file}");
    }
    let error = cli.fails(&["init"], 1, "ALREADY_INITIALIZED");
    assert!(error["details"]["path"].is_string());

    // --pm names the new repository, which may not exist yet.
    let data = cli.ok(&["init", "--pm", "sub/demo"]);
    assert_eq!(data["name"], "demo");
    assert!(cli.root().join("sub/demo/milepost.json").is_file());
}

/// Otherwise `init` could act on a different directory than expected.
#[test]
fn init_ignores_the_environment_variable() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let status = milepost(a.path())
        .arg("init")
        .env("MILEPOST_PM", b.path())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(a.path().join("milepost.json").is_file());
    assert!(!b.path().join("milepost.json").exists());
}

#[test]
fn version_works_everywhere() {
    let dir = tempfile::tempdir().unwrap();
    let output = milepost(dir.path())
        .args(["version", "--json"])
        .output()
        .unwrap();
    let expected = json!({"version": env!("CARGO_PKG_VERSION"), "schema_versions": [1]});
    assert_eq!(read_json(&output)["data"], expected);
}

#[test]
fn wrong_usage_is_reported_in_the_requested_format() {
    let cli = Cli::new();
    for args in [
        &["dance"][..],
        &[],
        &["list", "cats"],
        &["story", "new"],
        &["task", "move", "x", "done", "--force"],
        &["task", "move", "x", "done", "--reason", "y"],
        &[
            "task",
            "new",
            "T",
            "--story",
            "x",
            "--repo",
            "core",
            "--test",
            "no-command",
        ],
        &["--as", ""],
    ] {
        cli.fails(args, 2, "USAGE");
    }
    let output = milepost(cli.root()).arg("dance").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(output.stderr.starts_with(b"error: "));

    // Behind `--` it is a normal argument and does not ask for JSON.
    let output = milepost(cli.root())
        .args(["dance", "--", "--json"])
        .output()
        .unwrap();
    assert!(output.stdout.is_empty());
}

#[test]
fn help_is_not_an_error() {
    let cli = Cli::new();
    assert!(
        cli.ok(&["--help"])["help"]
            .as_str()
            .unwrap()
            .contains("Usage")
    );
    assert!(
        cli.text(&["task", "new", "--help"])
            .contains("--depends-on")
    );
}

// --- finding the repository ---

#[test]
fn the_repository_is_found_by_option_variable_and_parents() {
    let cli = Cli::new();
    let elsewhere = tempfile::tempdir().unwrap();
    let deep = cli.root().join("tasks/deep");
    fs::create_dir_all(&deep).unwrap();
    let list = |cwd: &Path| {
        let mut command = milepost(cwd);
        command.args(["list", "stories", "--json"]);
        command
    };

    assert!(list(&deep).status().unwrap().success());
    assert!(
        list(elsewhere.path())
            .arg("--pm")
            .arg(cli.root())
            .status()
            .unwrap()
            .success()
    );
    assert!(
        list(elsewhere.path())
            .env("MILEPOST_PM", cli.root())
            .status()
            .unwrap()
            .success()
    );

    let output = list(elsewhere.path()).output().unwrap();
    assert_eq!(output.status.code(), Some(3));
    let error = &read_json(&output)["error"];
    assert_eq!(error["code"], "PM_NOT_FOUND");
    let message = error["message"].as_str().unwrap();
    assert!(
        message.contains("--pm") && message.contains("MILEPOST_PM"),
        "{message}"
    );
}

// --- repositories ---

#[test]
fn repositories() {
    let cli = Cli::new();
    cli.fails(&["repo", "add", "core", "other"], 1, "ALREADY_EXISTS");
    cli.fails(&["repo", "add", "", "url"], 2, "INVALID_ARGUMENT");
    cli.fails(&["repo", "path", "web", "."], 3, "NOT_FOUND");
    cli.fails(&["repo", "path", "core", "missing"], 1, "IO_ERROR");
    cli.fails(
        &["repo", "path", "core", "milepost.json"],
        2,
        "INVALID_ARGUMENT",
    );

    // The path is relative to the current directory, not to the PM root.
    let sub = cli.root().join("sub");
    fs::create_dir_all(sub.join("core")).unwrap();
    cli.fails(&["repo", "path", "core", "sub/core"], 6, "REPO_UNAVAILABLE");
    let git = Command::new("git")
        .args(["init", "-q", "core"])
        .current_dir(&sub)
        .status()
        .unwrap();
    assert!(git.success());
    let output = milepost(&sub)
        .args(["repo", "path", "core", "core", "--json"])
        .output()
        .unwrap();
    let expected = sub.join("core").canonicalize().unwrap();
    assert_eq!(read_json(&output)["data"]["path"], json!(expected));
    let local = fs::read_to_string(cli.root().join(".milepost/local.json")).unwrap();
    let local: Value = serde_json::from_str(&local).unwrap();
    assert_eq!(local["paths"]["core"], json!(expected));
}

// --- creating ---

#[test]
fn milestone_story_and_task_belong_together() {
    let cli = Cli::new();
    let milestone = id(&cli.ok(&["milestone", "new", "1.0"])["milestone"]);
    let story = cli.ok(&["story", "new", "Feature A", "--milestone", &milestone])["story"].clone();
    assert_eq!(
        (&story["milestone"], &story["status"]),
        (&json!(milestone), &json!("todo"))
    );
    let story = id(&story);
    let first = cli.task(&story, &["--type", "test"]);
    let second = cli.task(
        &story,
        &[
            "--depends-on",
            &first,
            "--test",
            "unit=X=1 make test",
            "--test",
            "lint=make lint",
            "--contract",
            "contracts/a/user.schema.json",
        ],
    );

    let shown = cli.ok(&["show", &second]);
    let task = &shown["task"];
    assert_eq!(task["type"], "code");
    assert_eq!(task["repo"], "core");
    assert_eq!(task["depends_on"], json!([first]));
    assert_eq!(task["contracts"], json!(["contracts/a/user.schema.json"]));
    assert_eq!(
        task["tests"],
        json!([{"id": "unit", "cmd": "X=1 make test"}, {"id": "lint", "cmd": "make lint"}])
    );
    assert_eq!(
        (&task["state"], &task["category"]),
        (&json!("open"), &json!("todo"))
    );
    assert_eq!(task["unmet_dependencies"], json!([first]));
    assert_eq!(shown["events"], json!([]));

    let shown = cli.ok(&["show", &story]);
    assert_eq!(shown["story"]["title"], "Feature A");
    assert_eq!(shown["tasks"].as_array().unwrap().len(), 2);
    let shown = cli.ok(&["show", &milestone]);
    assert_eq!(id(&shown["stories"][0]), story);
}

#[test]
fn new_tasks_need_valid_references() {
    let cli = Cli::new();
    let story = cli.story();
    let new = |story: &str, repo: &str, extra: &[&str], exit, code: &str| {
        let args = ["task", "new", "T", "--story", story, "--repo", repo];
        cli.fails(&[&args, extra].concat(), exit, code)
    };
    new("ffffffff", "core", &[], 3, "NOT_FOUND");
    new(&story, "web", &[], 3, "NOT_FOUND");
    // A story id is not a task id.
    new(&story, "core", &["--depends-on", &story], 3, "NOT_FOUND");
    new(
        &story,
        "core",
        &["--type", "party"],
        1,
        "WORKFLOW_UNAVAILABLE",
    );
    new(
        &story,
        "core",
        &["--contract", "contracts/../a"],
        2,
        "INVALID_ARGUMENT",
    );
    new(
        &story,
        "core",
        &["--contract", "a.json"],
        2,
        "INVALID_ARGUMENT",
    );
    let error = new(
        &story,
        "core",
        &["--test", "a=x", "--test", "a=y"],
        2,
        "INVALID_ARGUMENT",
    );
    assert_eq!(error["details"]["violations"][0]["field"], "/tests/1/id");
    cli.fails(&["story", "new", ""], 2, "INVALID_ARGUMENT");
    cli.fails(
        &["story", "new", "S", "--milestone", &story],
        3,
        "NOT_FOUND",
    );
    assert_eq!(cli.ok(&["list"])["tasks"], json!([]));
}

#[test]
fn a_missing_contract_is_only_a_warning() {
    let cli = Cli::new();
    let story = cli.story();
    let args = [
        "task",
        "new",
        "T",
        "--story",
        &story,
        "--repo",
        "core",
        "--contract",
        "contracts/new.json",
    ];
    let output = cli.run(&args);
    assert!(output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.starts_with("warning: ") && stderr.contains("contracts/new.json"),
        "{stderr}"
    );
}

// --- ids ---

#[test]
fn ids_can_be_shortened_unless_ambiguous() {
    let cli = Cli::new();
    let story = cli.story();
    let (a, b) = (cli.task(&story, &[]), cli.task(&story, &[]));
    assert_eq!(id(&cli.ok(&["show", &a[..35]])["task"])[..35], a[..35]);

    // Ids created shortly after each other share the time at the beginning.
    let error = cli.fails(&["task", "comment", &a[..6], "x"], 3, "AMBIGUOUS_ID");
    assert_eq!(error["details"]["matches"], json!([a, b]));
    // `show` also searches stories.
    let error = cli.fails(&["show", &a[..6]], 3, "AMBIGUOUS_ID");
    assert_eq!(error["details"]["matches"].as_array().unwrap().len(), 3);
    cli.fails(&["show", "ffff"], 3, "NOT_FOUND");
}

// --- moving ---

#[test]
fn a_task_moves_through_its_workflow() {
    let cli = Cli::new();
    let story = cli.story();
    let task = cli.task(&story, &[]);
    let story_status = || cli.ok(&["show", &story])["story"]["status"].clone();

    let moved = cli.ok(&["task", "move", &task, "in_progress"]);
    assert_eq!(moved["task"]["state"], "in_progress");
    let event = &moved["event"];
    assert_eq!(
        (&event["by"], &event["type"]),
        (&json!("tester"), &json!("transition"))
    );
    assert_eq!(
        (&event["from"], &event["prev"]),
        (&json!("open"), &json!([]))
    );
    assert_eq!(story_status(), "active");

    let error = cli.fails(
        &["task", "move", &task, "released"],
        4,
        "INVALID_TRANSITION",
    );
    assert_eq!(
        error["details"],
        json!({"from": "in_progress", "to": "released", "allowed": ["cancelled", "review"]})
    );
    cli.fails(&["task", "move", &task, "nowhere"], 4, "INVALID_TRANSITION");
    let error = cli.fails(&["task", "move", &task, "review"], 4, "GUARD_FAILED");
    assert_eq!(error["details"]["failures"][0]["guard"], "has_commit");
    // Refused moves leave no trace.
    assert_eq!(
        cli.ok(&["show", &task])["events"].as_array().unwrap().len(),
        1
    );

    cli.put_link(&task);
    cli.ok(&["task", "move", &task, "review"]);
    cli.ok(&["task", "move", &task, "done"]);
    assert_eq!(story_status(), "done");
    cli.fails(&["task", "move", &task, "released"], 4, "GUARD_FAILED");
}

#[test]
fn dependencies_block_and_force_records_the_reason() {
    let cli = Cli::new();
    let story = cli.story();
    let first = cli.task(&story, &[]);
    let second = cli.task(&story, &["--depends-on", &first]);
    let error = cli.fails(&["task", "move", &second, "in_progress"], 4, "GUARD_FAILED");
    assert_eq!(
        error["details"]["failures"][0]["dependencies"],
        json!([first])
    );

    let force = [
        "task",
        "move",
        &second,
        "in_progress",
        "--force",
        "--reason",
    ];
    cli.fails(&[&force[..], &[" "]].concat(), 2, "INVALID_ARGUMENT");
    let moved = cli.ok(&[&force[..], &["urgent"]].concat());
    let event = &moved["event"];
    assert_eq!(
        (&event["forced"], &event["reason"]),
        (&json!(true), &json!("urgent"))
    );
    assert!(event.get("evidence").is_none());
    assert!(
        cli.text(&["show", &second])
            .contains("open -> in_progress (forced: urgent)")
    );
}

#[test]
fn the_default_workflows_for_tests_and_documents() {
    for kind in ["test", "doc"] {
        let cli = Cli::new();
        let story = cli.story();
        let first = cli.task(&story, &["--type", kind]);
        let task = cli.task(&story, &["--type", kind, "--depends-on", &first]);
        let error = cli.fails(&["task", "move", &task, "in_progress"], 4, "GUARD_FAILED");
        assert_eq!(error["details"]["failures"][0]["guard"], "deps_done");
        cli.ok(&["task", "move", &first, "in_progress"]);
        cli.ok(&["task", "move", &first, "done", "--force", "--reason", "x"]);
        cli.ok(&["task", "move", &task, "in_progress"]);
        cli.fails(&["task", "move", &task, "done"], 4, "GUARD_FAILED");
        cli.put_link(&task);
        let moved = cli.ok(&["task", "move", &task, "done"]);
        assert_eq!(moved["task"]["category"], "done");
    }
}

#[test]
fn finished_and_cancelled_tasks_can_be_reopened() {
    for kind in ["code", "test", "doc"] {
        let cli = Cli::new();
        let story = cli.story();
        let task = cli.task(&story, &["--type", kind]);
        cli.put_event(
            &task,
            "0193a5d0-7d4e-7b8a-9a0e-00000000000a",
            json!({"type": "transition", "from": "review", "to": "done", "prev": []}),
        );
        cli.ok(&["task", "move", &task, "in_progress"]);
        cli.ok(&["task", "move", &task, "cancelled"]);
        let moved = cli.ok(&["task", "move", &task, "open"]);
        assert_eq!(moved["task"]["category"], "todo", "{kind}");
    }
}

#[test]
fn init_mentions_a_missing_git_repository() {
    let stderr = |dir: &Path| {
        let output = milepost(dir).arg("init").output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };
    let dir = tempfile::tempdir().unwrap();
    assert!(stderr(dir.path()).contains("git init"));
    let dir = tempfile::tempdir().unwrap();
    let git = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(git.success());
    assert_eq!(stderr(dir.path()), "");
}

#[test]
fn parallel_transitions_are_shown_and_resolved() {
    let cli = Cli::new();
    let story = cli.story();
    let task = cli.task(&story, &[]);
    let (a, b) = (
        "0193a5d0-7d4e-7b8a-9a0e-00000000000a",
        "0193a5d0-7d4e-7b8a-9a0e-00000000000b",
    );
    cli.put_event(
        &task,
        a,
        json!({"type": "transition", "from": "open", "to": "in_progress", "prev": []}),
    );
    cli.put_event(
        &task,
        b,
        json!({"type": "transition", "from": "open", "to": "cancelled", "prev": []}),
    );

    let shown = cli.ok(&["show", &task]);
    assert_eq!(
        (&shown["task"]["state"], &shown["task"]["conflict"]),
        (&json!("cancelled"), &json!(true))
    );
    assert_eq!(shown["chain"]["heads"], json!([a, b]));
    assert!(cli.text(&["list"]).contains("cancelled (conflict)"));

    let error = cli.fails(&["task", "move", &task, "done"], 4, "INVALID_TRANSITION");
    assert_eq!(
        error["details"]["heads"],
        json!(["cancelled", "in_progress"])
    );
    let error = cli.fails(&["task", "move", &task, "review"], 4, "GUARD_FAILED");
    assert_eq!(error["details"]["failures"][0]["guard"], "has_commit");
    let moved = cli.ok(&["task", "move", &task, "cancelled"]);
    assert_eq!(moved["event"]["prev"], json!([a, b]));
    assert_eq!(moved["task"]["conflict"], false);
}

// --- comments and actors ---

#[test]
fn comments_are_kept_as_written() {
    let cli = Cli::new();
    let story = cli.story();
    let task = cli.task(&story, &[]);
    let text = "# Titel\n\n„äöü“ \u{1b}[31mred";
    cli.ok(&["task", "comment", &task, text]);
    cli.ok(&["task", "comment", &task, "--", "--json"]);
    let events = cli.ok(&["show", &task])["events"].clone();
    assert_eq!(
        (&events[0]["text"], &events[1]["text"]),
        (&json!(text), &json!("--json"))
    );
    // People get one line per event, without terminal sequences.
    let shown = cli.text(&["show", &task]);
    assert!(
        !shown.contains('\u{1b}') && shown.contains("comment: # Titel"),
        "{shown}"
    );
}

#[test]
fn the_actor_comes_from_option_settings_or_git() {
    let cli = Cli::new();
    let story = cli.story();
    let task = cli.task(&story, &[]);
    let git_config = cli.root().join("gitconfig");
    let comment = |extra: &[&str], git: bool| {
        let mut command = milepost(cli.root());
        command
            .args(["--json", "task", "comment", &task, "x"])
            .args(extra);
        if git {
            command.env("GIT_CONFIG_GLOBAL", &git_config);
        }
        read_json(&command.output().unwrap())
    };

    let error = comment(&[], false);
    assert_eq!(error["error"]["code"], "ACTOR_UNKNOWN");
    for hint in ["--as", "local.json", "git config user.name"] {
        assert!(
            error["error"]["message"].as_str().unwrap().contains(hint),
            "{hint}"
        );
    }
    fs::write(&git_config, "[user]\n\tname = Git Name\n").unwrap();
    assert_eq!(comment(&[], true)["data"]["event"]["by"], "Git Name");
    cli.write(
        ".milepost/local.json",
        r#"{"schema": 1, "actor": "daniel"}"#,
    );
    assert_eq!(comment(&[], true)["data"]["event"]["by"], "daniel");
    assert_eq!(
        comment(&["--as", "agent:claude"], true)["data"]["event"]["by"],
        "agent:claude"
    );
}

// --- listing and broken files ---

#[test]
fn lists() {
    let cli = Cli::new();
    assert_eq!(cli.ok(&["list"]), json!({"tasks": []}));
    let milestone = id(&cli.ok(&["milestone", "new", "1.0"])["milestone"]);
    let story = cli.story();
    let task = cli.task(&story, &[]);
    assert_eq!(id(&cli.ok(&["list", "tasks"])["tasks"][0]), task);
    assert_eq!(id(&cli.ok(&["list", "stories"])["stories"][0]), story);
    assert_eq!(
        id(&cli.ok(&["list", "milestones"])["milestones"][0]),
        milestone
    );
    assert_eq!(cli.text(&["list"]), format!("{task}  open  Build it\n"));
}

#[test]
fn broken_files_are_named_and_do_not_stop_the_rest() {
    let cli = Cli::new();
    let story = cli.story();
    let (broken, fine) = (cli.task(&story, &[]), cli.task(&story, &[]));
    let event = format!("tasks/{broken}/events/0193a5d0-7d4e-7b8a-9a0e-00000000000a.json");
    cli.write(&event, "{");

    let output = cli.run(&["list"]);
    assert!(output.status.success());
    let tasks = read_json(&output)["data"]["tasks"].clone();
    assert_eq!(
        (&tasks[0]["state"], &tasks[0]["category"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(tasks[1]["state"], "open");
    assert!(String::from_utf8(output.stderr).unwrap().contains(&event));

    let force = [
        "task",
        "move",
        &broken,
        "cancelled",
        "--force",
        "--reason",
        "x",
    ];
    let error = cli.fails(&force, 1, "SCHEMA_ERROR");
    assert!(
        error["message"].as_str().unwrap().contains(&event),
        "{error}"
    );
    cli.ok(&["task", "move", &fine, "in_progress"]);
}

#[test]
fn files_from_a_newer_version_are_refused() {
    let cli = Cli::new();
    cli.write("repos.json", r#"{"schema": 2, "repos": {}}"#);
    let error = cli.fails(&["repo", "add", "x", "y"], 1, "SCHEMA_ERROR");
    assert_eq!(error["details"]["violations"][0]["field"], "/schema");
    cli.write("milepost.json", r#"{"schema": 2}"#);
    cli.fails(&["list"], 1, "SCHEMA_ERROR");
}

#[cfg(unix)]
#[test]
fn a_closed_pipe_is_not_an_error() {
    let cli = Cli::new();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = milepost(cli.root())
        .args(["version"])
        .stdout(writer)
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
}
