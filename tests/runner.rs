//! Phase 5: running tests in worktrees and the gate that relies on them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::{World, commit, git};
use serde_json::{Value, json};

/// A task in `review`, linked to a commit with the file `data` ("committed").
fn in_review(tests: &Value) -> World {
    let world = World::new();
    fs::write(world.code().join("data"), "committed").unwrap();
    git(&world.code(), &["add", "data"]);
    commit(&world.code());
    set(&world, "tests", tests);
    world.link("--branch", "main");
    for state in ["in_progress", "review"] {
        world.ok(&["task", "move", &world.task, state]);
    }
    world
}

fn one_test(cmd: &str) -> World {
    in_review(&json!([{"id": "unit", "cmd": cmd}]))
}

fn task_file(world: &World) -> PathBuf {
    world.pm().join("tasks").join(&world.task).join("task.json")
}

/// Edits `task.json` by hand.
fn set(world: &World, key: &str, value: &Value) {
    let path = task_file(world);
    let mut task: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    task[key] = value.clone();
    fs::write(path, task.to_string()).unwrap();
}

fn runs(world: &World) -> Vec<Value> {
    let events = world.ok(&["show", &world.task])["events"].clone();
    let events = events.as_array().unwrap().iter();
    events
        .filter(|event| event["type"] == "test_run")
        .cloned()
        .collect()
}

fn status(world: &World) -> Value {
    world.ok(&["show", &world.task])["task"]["test_status"][0]["status"].clone()
}

/// Nothing temporary is left, neither on disk nor in git.
fn assert_clean(world: &World) {
    let left: Vec<_> = fs::read_dir(world.tmp())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert!(left.is_empty(), "{left:?}");
    let worktrees = git(&world.code(), &["worktree", "list"]);
    assert_eq!(worktrees.lines().count(), 1, "{worktrees}");
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "timed out: {what}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Starts `task test` and waits until the test itself is running.
fn start_blocking_test(world: &World) -> Child {
    let child = world
        .command(&["task", "test", &world.task])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let marker = world.dir.path().join("running");
    wait_until("test is running", || marker.exists());
    fs::remove_file(marker).unwrap();
    child
}

fn blocking(world: &World) {
    let marker = world.dir.path().join("running");
    let cmd = format!("touch '{}'; sleep 20", marker.display());
    set(world, "tests", &json!([{"id": "unit", "cmd": cmd}]));
}

fn signal(child: &Child, name: &str) {
    let status = Command::new("kill")
        .args([name, &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

// --- running ---

#[test]
fn move_runs_missing_tests_and_records_the_evidence() {
    let world = in_review(&json!([
        {"id": "unit", "cmd": "echo out; echo err >&2"},
        {"id": "lint", "cmd": "true", "timeout": 30}
    ]));
    // The first result exists already and is not produced again.
    let first = world.ok(&["task", "test", &world.task, "unit"]);
    assert_eq!(first["runs"].as_array().unwrap().len(), 1);
    let moved = world.ok(&["task", "move", &world.task, "done"]);
    assert_eq!(moved["runs"].as_array().unwrap().len(), 1);
    assert_eq!(moved["runs"][0]["event"]["test"], "lint");
    let evidence = json!([
        first["runs"][0]["event"]["id"],
        moved["runs"][0]["event"]["id"]
    ]);
    assert_eq!(moved["event"]["evidence"], evidence);

    let run = &first["runs"][0]["event"];
    assert_eq!(
        (&run["result"], &run["exit_code"]),
        (&json!("pass"), &json!(0))
    );
    assert_eq!(run["contracts_hash"], Value::Null);
    let log = PathBuf::from(first["runs"][0]["log"].as_str().unwrap());
    assert!(log.ends_with(format!(
        ".milepost/logs/{}.log",
        run["id"].as_str().unwrap()
    )));
    assert_eq!(fs::read(&log).unwrap(), b"out\nerr\n");
    // Without the log the result is just as valid.
    fs::remove_file(log).unwrap();
    assert_eq!(status(&world), "passed");
    assert_clean(&world);
}

#[test]
fn a_failed_test_blocks_until_it_is_run_again() {
    let world = one_test("exit 3");
    let error = world.fails(&["task", "test", &world.task], 7, "TEST_FAILED");
    let run = &error["details"]["runs"][0]["event"];
    assert_eq!(
        (&run["result"], &run["exit_code"]),
        (&json!("fail"), &json!(3))
    );

    // The result is neither missing nor outdated, so it is not repeated.
    let error = world.fails(&["task", "move", &world.task, "done"], 4, "GUARD_FAILED");
    assert_eq!(
        error["details"]["failures"][0]["tests"][0]["status"],
        "failed"
    );
    assert_eq!(runs(&world).len(), 1);

    set(&world, "tests", &json!([{"id": "unit", "cmd": "false"}]));
    let error = world.fails(&["task", "move", &world.task, "done"], 4, "GUARD_FAILED");
    assert_eq!(error["details"]["runs"][0]["event"]["result"], "fail");
    world.ok(&[
        "task",
        "move",
        &world.task,
        "done",
        "--force",
        "--reason",
        "x",
    ]);
    assert_eq!(runs(&world).len(), 2);
}

#[test]
fn a_timeout_is_recorded() {
    let world = in_review(&json!([{"id": "unit", "cmd": "sleep 60", "timeout": 1}]));
    world.fails(&["task", "test", &world.task], 7, "TEST_FAILED");
    let run = &runs(&world)[0];
    assert_eq!(
        (&run["result"], run.get("exit_code")),
        (&json!("timeout"), None)
    );
    assert_eq!(status(&world), "timeout");

    // Without its own timeout the local default applies.
    set(&world, "tests", &json!([{"id": "unit", "cmd": "sleep 60"}]));
    let config = world.pm().join(".milepost/local.json");
    let mut local: Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    local["default_timeout"] = json!(1);
    fs::write(config, local.to_string()).unwrap();
    world.fails(&["task", "test", &world.task], 7, "TEST_FAILED");
    assert_eq!(runs(&world)[1]["result"], "timeout");
    assert_clean(&world);
}

#[test]
fn tests_see_exactly_the_commit() {
    let world = one_test(
        "test \"$(cat data)\" = committed && test ! -e untracked && git diff --quiet HEAD \
         && test \"$(git log --format=%s -1)\" = x && echo changed > data",
    );
    fs::write(world.code().join("data"), "local change").unwrap();
    fs::write(world.code().join("untracked"), "").unwrap();
    // As if called from a git hook of another repository.
    let output = world
        .command(&["task", "test", &world.task])
        .env("GIT_DIR", world.pm().join(".git"))
        .env("GIT_INDEX_FILE", "/nonexistent")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fs::read(world.code().join("data")).unwrap(),
        b"local change"
    );
    assert_clean(&world);
}

#[test]
fn nothing_is_recorded_without_the_requirements() {
    let world = World::new();
    commit(&world.code());
    assert_eq!(world.ok(&["task", "test", &world.task])["runs"], json!([]));
    set(&world, "tests", &json!([{"id": "unit", "cmd": "true"}]));
    world.fails(&["task", "test", &world.task], 6, "COMMIT_NOT_FOUND");
    world.fails(&["task", "test", &world.task, "other"], 3, "NOT_FOUND");
    world.link("--branch", "main");
    set(&world, "contracts", &json!(["contracts/a.json"]));
    world.fails(&["task", "test", &world.task], 1, "CONTRACT_UNAVAILABLE");
    set(&world, "contracts", &json!([]));
    fs::remove_file(world.pm().join(".milepost/local.json")).unwrap();
    world.fails(&["task", "test", &world.task], 6, "REPO_UNAVAILABLE");
    assert!(runs(&world).is_empty());
}

#[test]
fn infrastructure_problems_are_recorded_as_errors() {
    let world = one_test("true");
    // A repository without the linked commit.
    let other = world.dir.path().join("other");
    fs::create_dir(&other).unwrap();
    git(&other, &["init", "-q"]);
    world.ok(&["repo", "path", "core", "../other"]);
    world.fails(&["task", "test", &world.task], 7, "TEST_FAILED");
    world.ok(&["repo", "path", "core", "../code"]);

    // The worktree cannot be created.
    let output = world
        .command(&["task", "test", &world.task])
        .env("TMPDIR", world.dir.path().join("missing"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(7));

    let runs = runs(&world);
    assert!(
        runs[0]["message"].as_str().unwrap().contains("fetch"),
        "{}",
        runs[0]
    );
    assert!(
        runs[1]["message"]
            .as_str()
            .unwrap()
            .contains("cannot create"),
        "{}",
        runs[1]
    );
    for run in &runs {
        assert_eq!(
            (&run["result"], run.get("exit_code")),
            (&json!("error"), None)
        );
    }
    assert_eq!(status(&world), "error");
    assert_clean(&world);
}

#[test]
fn a_test_that_destroys_its_worktree_is_cleaned_up() {
    for cmd in [
        "rm -rf .git",
        "rm -rf \"$PWD\"",
        "rm -rf \"$MILEPOST_CONTRACTS_DIR\"",
        "touch new",
    ] {
        let world = one_test(cmd);
        world.ok(&["task", "test", &world.task]);
        assert_clean(&world);
    }
}

// --- contracts ---

#[test]
fn contracts_are_provided_with_their_paths_and_invalidate_results() {
    let world = one_test(
        "cd \"$MILEPOST_CONTRACTS_DIR\" && test \"$(cat contracts/a/user.json contracts/b/user.json)\" = AB \
         && ! ls \"$OLDPWD\"/contracts",
    );
    for (dir, content) in [("a", "A"), ("b", "B")] {
        let dir = world.pm().join("contracts").join(dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("user.json"), content).unwrap();
    }
    set(
        &world,
        "contracts",
        &json!(["contracts/b/user.json", "contracts/a/user.json"]),
    );
    world.ok(&["task", "test", &world.task]);
    assert_eq!(status(&world), "passed");

    let contract = world.pm().join("contracts/a/user.json");
    fs::write(&contract, "changed").unwrap();
    assert_eq!(status(&world), "outdated");
    world.fails(&["task", "move", &world.task, "done"], 4, "GUARD_FAILED");
    assert_eq!(status(&world), "failed");
    // With the old content the newest result is outdated, so the test runs again.
    fs::write(&contract, "A").unwrap();
    world.ok(&["task", "move", &world.task, "done"]);
    assert_eq!(runs(&world).len(), 3);
}

// --- changes and other processes at the same time ---

#[test]
fn a_definition_changed_during_the_run_does_not_count() {
    let world = World::new();
    commit(&world.code());
    world.link("--branch", "main");
    let file = task_file(&world);
    let cmd = format!(
        "sed 's/ORIGINAL/CHANGED/' '{0}' > '{0}.new' && mv '{0}.new' '{0}' # ORIGINAL",
        file.display()
    );
    set(&world, "tests", &json!([{"id": "unit", "cmd": cmd}]));
    for state in ["in_progress", "review"] {
        world.ok(&["task", "move", &world.task, state]);
    }
    let error = world.fails(&["task", "move", &world.task, "done"], 4, "GUARD_FAILED");
    assert_eq!(error["details"]["runs"][0]["event"]["result"], "pass");
    assert_eq!(
        error["details"]["failures"][0]["tests"][0]["status"],
        "outdated"
    );
}

#[test]
fn parallel_runs_do_not_disturb_each_other() {
    let world = one_test("true");
    let meeting = world.dir.path().join("meeting");
    fs::create_dir(&meeting).unwrap();
    // Each run waits until all of them are there, and checks its worktree then.
    let cmd = format!(
        "touch '{0}'/$$; until [ $(ls '{0}' | wc -l) -ge 3 ]; do sleep 0.05; done; sleep 0.3; test -e data",
        meeting.display()
    );
    set(
        &world,
        "tests",
        &json!([{"id": "unit", "cmd": cmd, "timeout": 20}]),
    );
    let children: Vec<Child> = (0..3)
        .map(|_| {
            let mut command = world.command(&["task", "test", &world.task]);
            command
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    assert_eq!(runs(&world).len(), 3);
    assert_clean(&world);
}

#[test]
fn an_interrupted_run_cleans_up_and_records_nothing() {
    for name in ["-INT", "-TERM"] {
        let world = one_test("true");
        blocking(&world);
        let child = start_blocking_test(&world);
        signal(&child, name);
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["error"]["code"], "INTERRUPTED");
        assert!(runs(&world).is_empty());
        assert_clean(&world);
    }
}

#[test]
fn leftovers_of_a_killed_run_are_removed_by_the_next_one() {
    let world = one_test("true");
    blocking(&world);
    let mut killed = start_blocking_test(&world);
    signal(&killed, "-KILL");
    killed.wait().unwrap();
    let left = || fs::read_dir(world.tmp()).unwrap().count();
    assert_eq!(left(), 3);

    // A run that is still alive, and worktrees of the user, must survive.
    let alive = start_blocking_test(&world);
    let own = world.dir.path().join("milepost-feature");
    git(
        &world.code(),
        &["worktree", "add", "-q", "--detach", own.to_str().unwrap()],
    );
    fs::write(own.join("work"), "unsaved").unwrap();
    set(&world, "tests", &json!([{"id": "unit", "cmd": "true"}]));
    world.ok(&["task", "test", &world.task]);
    assert_eq!(left(), 3, "only the living run may be left");
    assert_eq!(fs::read(own.join("work")).unwrap(), b"unsaved");

    signal(&alive, "-INT");
    let output = alive.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    git(
        &world.code(),
        &["worktree", "remove", "--force", own.to_str().unwrap()],
    );
    assert_clean(&world);
}

// --- command line ---

#[test]
fn a_timeout_can_be_given_when_creating_a_task() {
    let world = World::new();
    let story = world.ok(&["show", &world.task])["task"]["story"].clone();
    let new = [
        "task",
        "new",
        "T",
        "--repo",
        "core",
        "--story",
        story.as_str().unwrap(),
    ];
    let task = world.ok(&[
        &new[..],
        &["--test", "unit:90=A=1 make", "--test", "lint=make"],
    ]
    .concat());
    let expected =
        json!([{"id": "unit", "cmd": "A=1 make", "timeout": 90}, {"id": "lint", "cmd": "make"}]);
    assert_eq!(task["task"]["tests"], expected);
    world.fails(&[&new[..], &["--test", "unit:0=make"]].concat(), 2, "USAGE");
}
