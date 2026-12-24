//! Phase 6: `verify`, the complete workflow, and damaged repositories.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::PathBuf;

use common::{World, commit, git};
use milepost::projection::Projection;
use milepost::store::PmRepo;
use milepost::verify::{Options, verify};
use serde_json::{Value, json};

/// Event ids in the order of their number.
fn event_id(number: u32) -> String {
    format!("0193a5d0-7d4e-7b8a-9a0e-{number:012}")
}

struct Checked {
    world: World,
    /// Number and time of the last event written by hand.
    last: std::cell::Cell<u32>,
}

impl std::ops::Deref for Checked {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

impl Checked {
    /// A PM repository in git without any findings.
    fn new() -> Self {
        let world = World::new();
        git(&world.pm(), &["init", "-q"]);
        git(
            &world.code(),
            &["remote", "add", "origin", "git@example.com:core"],
        );
        let checked = Self {
            world,
            last: std::cell::Cell::new(0),
        };
        checked.save();
        checked
    }

    /// Commits everything in the PM repository.
    fn save(&self) {
        git(&self.pm(), &["add", "-A"]);
        git(&self.pm(), &["commit", "-q", "--allow-empty", "-m", "x"]);
    }

    /// The report, whether there are errors or not.
    fn verify(&self, options: &[&str]) -> Value {
        let (exit, mut value) = self.run(&[&["verify"], options].concat());
        let report = if exit == 0 {
            value["data"].take()
        } else {
            value["error"]["details"].take()
        };
        let failed = !report["errors"].as_array().unwrap().is_empty();
        assert_eq!(exit, if failed { 5 } else { 0 });
        report
    }

    /// The codes of all findings after committing.
    fn codes(&self, options: &[&str]) -> (Vec<String>, Vec<String>) {
        self.save();
        let report = self.verify(options);
        let codes = |key: &str| {
            let findings = report[key].as_array().unwrap().iter();
            findings
                .map(|finding| finding["code"].as_str().unwrap().to_owned())
                .collect()
        };
        (codes("errors"), codes("warnings"))
    }

    fn assert(&self, errors: &[&str], warnings: &[&str]) {
        self.assert_with(&[], errors, warnings);
    }

    fn assert_with(&self, options: &[&str], errors: &[&str], warnings: &[&str]) {
        let found = self.codes(options);
        assert_eq!(
            (found.0.as_slice(), found.1.as_slice()),
            (&to_vec(errors)[..], &to_vec(warnings)[..]),
            "{}",
            self.verify(options)
        );
    }

    fn file(&self, path: &str) -> PathBuf {
        self.pm().join(path)
    }

    fn task_path(&self) -> String {
        format!("tasks/{}/task.json", self.task)
    }

    fn write(&self, path: &str, content: &Value) {
        let path = self.file(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content.to_string()).unwrap();
    }

    fn edit(&self, path: &str, change: impl Fn(&mut Value)) {
        let mut value = serde_json::from_slice(&fs::read(self.file(path)).unwrap()).unwrap();
        change(&mut value);
        self.write(path, &value);
    }

    fn edit_task(&self, key: &str, value: &Value) {
        self.edit(&self.task_path(), |task| task[key] = value.clone());
    }

    /// Writes an event by hand and returns its id.
    fn event(&self, extra: Value) -> String {
        self.last.set(self.last.get() + 1);
        let id = event_id(self.last.get());
        let mut event = json!({"schema": 1, "id": id, "at": self.last.get(), "by": "x"});
        event
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        self.write(&format!("tasks/{}/events/{id}.json", self.task), &event);
        id
    }

    fn step(&self, from: &str, to: &str, prev: &[&str]) -> String {
        self.event(json!({"type": "transition", "from": from, "to": to, "prev": prev}))
    }

    fn put_link(&self, kind: &str, commit: &str) -> String {
        self.event(json!({"type": "link", "kind": kind, "value": "v1", "commit": commit}))
    }

    fn put_run(&self, test: &str, commit: &str, result: &str) -> String {
        self.event(json!({
            "type": "test_run", "test": test, "commit": commit, "duration": 1, "result": result,
            "test_hash": format!("sha256:{}", "0".repeat(64)), "contracts_hash": null
        }))
    }
}

fn to_vec(codes: &[&str]) -> Vec<String> {
    codes.iter().map(ToString::to_string).collect()
}

// --- the complete workflow (section 14) ---

#[test]
fn from_an_empty_repository_to_a_released_task() {
    let world = Checked::new();
    let milestone = world.ok(&["milestone", "new", "1.0"])["milestone"]["id"].clone();
    let new_story = [
        "story",
        "new",
        "Feature",
        "--milestone",
        milestone.as_str().unwrap(),
    ];
    let story = world.ok(&new_story)["story"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    fs::create_dir_all(world.file("contracts/a")).unwrap();
    fs::write(world.file("contracts/a/user.schema.json"), "{}").unwrap();
    let contract = world.ok(&[
        "task", "new", "Contract", "--story", &story, "--repo", "core", "--type", "test",
    ]);
    let contract = contract["task"]["id"].as_str().unwrap().to_owned();
    let build = world.ok(&[
        "task",
        "new",
        "Build",
        "--story",
        &story,
        "--repo",
        "core",
        "--depends-on",
        &contract,
        "--contract",
        "contracts/a/user.schema.json",
        "--test",
        "unit:30=test -f \"$MILEPOST_CONTRACTS_DIR/contracts/a/user.schema.json\"",
    ]);
    let build = build["task"]["id"].as_str().unwrap().to_owned();
    let status = || world.ok(&["show", &story])["story"]["status"].clone();
    assert_eq!(status(), "todo");

    commit(&world.code());
    world.fails(&["task", "move", &build, "in_progress"], 4, "GUARD_FAILED");
    world.ok(&["task", "move", &contract, "in_progress"]);
    world.ok(&["task", "link", &contract, "--commit", "HEAD"]);
    world.ok(&["task", "move", &contract, "done"]);
    assert_eq!(status(), "active");

    world.ok(&["task", "move", &build, "in_progress"]);
    commit(&world.code());
    world.ok(&["task", "link", &build, "--branch", "main"]);
    world.ok(&["task", "move", &build, "review"]);
    world.ok(&["task", "test", &build]);
    world.ok(&["task", "move", &build, "done"]);
    assert_eq!(status(), "done");
    git(&world.code(), &["tag", "v1"]);
    world.ok(&["task", "link", &build, "--release", "v1"]);
    world.ok(&["task", "move", &build, "released"]);
    assert_eq!(
        world.ok(&["show", milestone.as_str().unwrap()])["milestone"]["status"],
        "done"
    );

    let events = || {
        let events = fs::read_dir(world.file(&format!("tasks/{build}/events"))).unwrap();
        events.count()
    };
    let before = events();
    world.assert_with(&["--repos", "--rerun"], &[], &[]);
    // Not even running the tests again changes anything.
    assert_eq!(events(), before);
    assert_eq!(git(&world.pm(), &["status", "--porcelain"]), "");
    assert_eq!(fs::read_dir(world.tmp()).unwrap().count(), 0);
}

// --- files, workflows and references ---

#[test]
fn broken_files_are_errors() {
    let world = Checked::new();
    world.assert(&[], &[]);
    fs::write(world.file("workflows/doc.json"), "{").unwrap();
    fs::write(world.file("repos.json"), "{").unwrap();
    fs::write(world.file(".milepost/local.json"), "{").unwrap();
    world.assert(&["FILE_INVALID", "FILE_INVALID", "FILE_INVALID"], &[]);
}

#[test]
fn unreadable_events_do_not_cause_misleading_findings() {
    let world = Checked::new();
    let first = world.step("open", "in_progress", &[]);
    world.step("in_progress", "cancelled", &[&first]);
    fs::write(
        world.file(&format!("tasks/{}/events/{first}.json", world.task)),
        "{",
    )
    .unwrap();
    world.assert(&["FILE_INVALID"], &[]);
}

#[test]
fn the_structure_of_workflows() {
    let world = Checked::new();
    let states = json!({"open": {}, "trap": {}, "island": {}, "gone": {"final": "cancelled"}});
    world.edit("workflows/doc.json", |workflow| {
        workflow["states"] = states.clone();
        workflow["transitions"] = json!([
            {"from": "open", "to": "trap"}, {"from": "open", "to": "gone"}, {"from": "island", "to": "gone"}
        ]);
    });
    world.save();
    let report = world.verify(&[]);
    let messages: Vec<&str> = report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["message"].as_str().unwrap())
        .collect();
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert!(messages[0].contains("'island' cannot be reached"));
    assert!(messages[1].contains("no final state can be reached from 'trap'"));
    assert!(messages[2].contains("success"));
}

#[test]
fn references() {
    let world = Checked::new();
    let missing = event_id(99);
    let story = world.ok(&["show", &world.task])["task"]["story"]
        .as_str()
        .unwrap()
        .to_owned();
    world.edit(&format!("stories/{story}/story.json"), |s| {
        s["milestone"] = json!(missing)
    });
    world.edit_task("depends_on", &json!([missing]));
    world.edit_task("repo", &json!("web"));
    world.assert(&["REFERENCE_MISSING"; 3], &[]);
    world.edit_task("story", &json!(missing));
    world.assert(&["REFERENCE_MISSING"; 4], &[]);
}

#[test]
fn contracts() {
    let world = Checked::new();
    world.edit_task("contracts", &json!(["contracts/a.json"]));
    world.assert(&[], &["CONTRACT_MISSING"]);
    fs::create_dir(world.file("contracts")).unwrap();
    fs::write(world.file("contracts/a.json"), "").unwrap();
    world.assert(&[], &[]);
    fs::remove_file(world.file("contracts/a.json")).unwrap();
    std::os::unix::fs::symlink("../milepost.json", world.file("contracts/a.json")).unwrap();
    world.assert(&["CONTRACT_INVALID"], &[]);
}

#[test]
fn missing_workflows_and_undefined_states() {
    let world = Checked::new();
    world.step("open", "testing", &[]);
    world.assert(&["STATE_UNDEFINED"], &["NOT_ALLOWED_TODAY"]);
    world.edit_task("type", &json!("party"));
    world.assert(&["WORKFLOW_MISSING"], &[]);
}

// --- event chains ---

#[test]
fn conflicts_are_reported_until_they_are_resolved() {
    let world = Checked::new();
    let a = world.step("open", "in_progress", &[]);
    let b = world.step("open", "cancelled", &[]);
    world.save();
    let report = world.verify(&[]);
    assert_eq!(report["errors"][0]["code"], "CONFLICT");
    assert_eq!(report["errors"][0]["events"], json!([a, b]));
    assert_eq!(report["errors"][0]["task"], json!(world.task));

    world.ok(&["task", "move", &world.task, "cancelled"]);
    world.assert(&[], &[]);
}

/// Every kind of resolution the program writes must be accepted.
#[test]
fn resolutions_written_by_move_are_valid() {
    let hash = |world: &World| commit(&world.code());
    for (target, force) in [("in_progress", false), ("review", false), ("done", true)] {
        let world = Checked::new();
        let commit = hash(&world);
        world.put_link("commit", &commit);
        world.step("open", "in_progress", &[]);
        world.step("open", "in_progress", &[]);
        let mut args = vec!["task", "move", &world.task, target];
        if force {
            args.extend(["--force", "--reason", "x"]);
        }
        world.ok(&args);
        world.assert(&[], &[]);
    }
}

#[test]
fn broken_chains() {
    let world = Checked::new();
    let first = world.step("open", "in_progress", &[]);
    // `from` does not fit, although the workflow allows the transition.
    let second = world.step("open", "cancelled", &[&first]);
    world.assert(&["FROM_MISMATCH"], &[]);
    world.step("cancelled", "open", &[&second, &event_id(99)]);
    world.assert(&["PREV_MISSING", "FROM_MISMATCH"], &[]);

    let world = Checked::new();
    world.step("open", "in_progress", &[&event_id(2)]);
    world.step("in_progress", "open", &[&event_id(1)]);
    let (errors, _) = world.codes(&[]);
    assert_eq!(errors, ["PREV_CYCLE"]);
}

#[test]
fn resolutions_must_start_from_one_of_their_heads() {
    let world = Checked::new();
    let a = world.step("open", "in_progress", &[]);
    let b = world.step("open", "cancelled", &[]);
    world.step("done", "in_progress", &[&a, &b]);
    world.assert(&["FROM_MISMATCH"], &[]);
}

#[test]
fn forced_transitions_are_listed() {
    let world = Checked::new();
    let event = world.event(json!({
        "type": "transition", "from": "open", "to": "in_progress", "prev": [],
        "forced": true, "reason": "urgent"
    }));
    world.save();
    let report = world.verify(&[]);
    let expected = json!([{
        "task": world.task, "event": event, "at": 1, "by": "x",
        "from": "open", "to": "in_progress", "reason": "urgent"
    }]);
    assert_eq!(report["forced"], expected);
    assert_eq!(
        (&report["errors"], &report["warnings"]),
        (&json!([]), &json!([]))
    );
}

#[test]
fn a_changed_workflow_only_causes_warnings() {
    let world = Checked::new();
    world.step("open", "in_progress", &[]);
    world.edit("workflows/code.json", |workflow| {
        workflow["transitions"][0] = json!({"from": "open", "to": "review"});
    });
    world.assert(&[], &["NOT_ALLOWED_TODAY"]);
    world.edit("workflows/code.json", |workflow| {
        workflow["transitions"][0] = json!({"from": "open", "to": "in_progress"});
        workflow["initial"] = json!("review");
        workflow["transitions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"from": "review", "to": "open"}));
    });
    world.assert(&[], &["NOT_ALLOWED_TODAY"]);
}

// --- replay of guards ---

#[test]
fn guards_are_judged_by_the_events_of_that_time() {
    let world = Checked::new();
    let hash = commit(&world.code());
    let a = world.step("open", "in_progress", &[]);
    let b = world.step("in_progress", "review", &[&a]);
    let c = world.step("review", "done", &[&b]);
    world.step("done", "released", &[&c]);
    world.assert(&["GUARD_NOT_MET"; 3], &[]);
    // A link that exists but is too late may be a matter of clocks.
    let link = world.put_link("commit", &hash);
    world.assert(&["GUARD_NOT_MET"], &["CLOCK_SKEW"; 2]);
    world.put_link("release", &hash);
    world.assert_with(&["--repos"], &["COMMIT_MISSING"], &["CLOCK_SKEW"; 3]);
    git(&world.code(), &["tag", "v1"]);
    world.assert_with(&["--repos"], &[], &["CLOCK_SKEW"; 3]);
    let report = world.verify(&[]);
    assert_eq!(report["warnings"][0]["events"], json!([b, link]));
    let message = report["warnings"][0]["message"].as_str().unwrap();
    assert!(
        message.ends_with("3 s later (clock deviation?)"),
        "{message}"
    );
}

/// A release that is late has to contain the commit nevertheless.
#[test]
fn late_releases_are_checked_with_the_code_repository() {
    for (early_release, contained) in [(false, false), (true, false), (true, true)] {
        let world = Checked::new();
        let old = commit(&world.code());
        let new = commit(&world.code());
        git(&world.code(), &["tag", "v1"]);
        world.put_link("commit", &new);
        if early_release {
            world.put_link("release", &old);
        }
        let mut prev = world.step("open", "in_progress", &[]);
        for (from, to) in [
            ("in_progress", "review"),
            ("review", "done"),
            ("done", "released"),
        ] {
            prev = world.step(from, to, &[&prev]);
        }
        world.put_link("release", if contained { &new } else { &old });
        let late: &[&str] = if early_release { &[] } else { &["CLOCK_SKEW"] };
        world.assert(&[], late);
        if contained {
            world.assert_with(&["--repos"], &[], &["CLOCK_SKEW"]);
        } else {
            world.assert_with(&["--repos"], &["GUARD_NOT_MET"], late);
        }
    }
}

#[test]
fn dependencies_are_judged_by_their_state_at_that_time() {
    let world = Checked::new();
    let story = world.ok(&["show", &world.task])["task"]["story"]
        .as_str()
        .unwrap()
        .to_owned();
    let new = ["task", "new", "D", "--story", &story, "--repo", "core"];
    let dependency = world.ok(&new)["task"]["id"].as_str().unwrap().to_owned();
    world.edit_task("depends_on", &json!([dependency]));
    // The first event of the task is at 1, that of the dependency at `at`.
    let done = |at: u32| {
        let id = event_id(500);
        let event = json!({
            "schema": 1, "id": id, "at": at, "by": "x", "type": "transition",
            "from": "open", "to": "done", "prev": [], "forced": true, "reason": "x"
        });
        world.write(&format!("tasks/{dependency}/events/{id}.json"), &event);
    };
    world.step("open", "in_progress", &[]);
    done(0);
    world.assert(&[], &[]);
    done(5);
    world.assert(&[], &["DEPENDENCY_NOT_DONE"]);

    // Reopening it later leaves an active task without its precondition.
    done(0);
    world.ok(&["task", "move", &dependency, "in_progress"]);
    world.assert(&[], &["DEPENDENCY_REOPENED"]);
}

#[test]
fn dependency_cycles() {
    let world = Checked::new();
    world.edit_task("depends_on", &json!([world.task]));
    world.assert(&["DEPENDENCY_CYCLE"], &[]);
}

/// A task that has regularly reached `done` with the test `unit`.
fn done_with_test(cmd: &str) -> Checked {
    let world = Checked::new();
    commit(&world.code());
    world.edit_task("tests", &json!([{"id": "unit", "cmd": cmd}]));
    world.link("--branch", "main");
    for state in ["in_progress", "review", "done"] {
        world.ok(&["task", "move", &world.task, state]);
    }
    world
}

#[test]
fn changed_tests_make_the_history_not_fully_verifiable() {
    let world = done_with_test("true");
    world.assert(&[], &[]);
    for tests in [
        json!([{"id": "unit", "cmd": "true || false"}]),
        json!([{"id": "unit", "cmd": "true", "timeout": 5}]),
        json!([{"id": "unit", "cmd": "true"}, {"id": "new", "cmd": "true"}]),
        json!([]),
    ] {
        world.edit_task("tests", &tests);
        world.assert(&[], &["NOT_FULLY_VERIFIABLE"]);
    }
    world.edit_task("tests", &json!([{"id": "unit", "cmd": "true"}]));
    fs::create_dir(world.file("contracts")).unwrap();
    fs::write(world.file("contracts/a.json"), "").unwrap();
    world.edit_task("contracts", &json!(["contracts/a.json"]));
    world.assert(&[], &["NOT_FULLY_VERIFIABLE"]);
}

#[test]
fn evidence_must_support_the_transition() {
    // Each case returns the evidence for a transition with current commit c1.
    type Case = fn(&Checked) -> Vec<String>;
    let cases: [(Case, &[&str]); 6] = [
        (|_| vec![event_id(900)], &["EVIDENCE_INVALID"]),
        (|w| vec![w.put_link("commit", "c1")], &["EVIDENCE_INVALID"]),
        (
            |w| vec![w.put_run("unit", "c1", "fail")],
            &["EVIDENCE_INVALID"],
        ),
        (
            |w| vec![w.put_run("unit", "c0", "pass")],
            &["EVIDENCE_INVALID"],
        ),
        // Only the hashes differ from today's.
        (|w| vec![w.put_run("unit", "c1", "pass")], &[]),
        (|_| vec![], &[]),
    ];
    for (number, (case, errors)) in cases.into_iter().enumerate() {
        let world = Checked::new();
        world.edit_task("tests", &json!([{"id": "unit", "cmd": "true"}]));
        let a = world.step("open", "in_progress", &[]);
        world.put_link("commit", "c1");
        let b = world.step("in_progress", "review", &[&a]);
        let evidence = case(&world);
        world.event(json!({
            "type": "transition", "from": "review", "to": "done", "prev": [b], "evidence": evidence
        }));
        let warnings: &[&str] = if errors.is_empty() {
            &["NOT_FULLY_VERIFIABLE"]
        } else {
            &[]
        };
        println!("case {number}");
        world.assert(errors, warnings);
    }
}

#[test]
fn evidence_from_later_is_only_a_matter_of_clocks_if_it_fits() {
    let skewed: &[&str] = &["CLOCK_SKEW", "NOT_FULLY_VERIFIABLE"];
    let invalid: &[&str] = &["EVIDENCE_INVALID"];
    for (commit, result, errors, warnings) in [
        ("c1", "pass", &[][..], skewed),
        ("c1", "fail", invalid, &[]),
        ("c0", "pass", invalid, &[]),
    ] {
        let world = Checked::new();
        world.edit_task("tests", &json!([{"id": "unit", "cmd": "true"}]));
        let a = world.step("open", "in_progress", &[]);
        world.put_link("commit", "c1");
        let b = world.step("in_progress", "review", &[&a]);
        world.event(json!({
            "type": "transition", "from": "review", "to": "done", "prev": [b],
            "evidence": [event_id(5)]
        }));
        assert_eq!(world.put_run("unit", commit, result), event_id(5));
        world.assert(errors, warnings);
    }
}

#[test]
fn evidence_for_a_commit_whose_link_is_late() {
    let world = Checked::new();
    world.edit_task("tests", &json!([{"id": "unit", "cmd": "true"}]));
    let a = world.step("open", "in_progress", &[]);
    world.put_link("commit", "c1");
    let b = world.step("in_progress", "review", &[&a]);
    let run = world.put_run("unit", "c2", "pass");
    world.event(json!({
        "type": "transition", "from": "review", "to": "done", "prev": [b], "evidence": [run]
    }));
    world.assert(&["EVIDENCE_INVALID"], &[]);
    world.put_link("commit", "c2");
    world.assert(&[], &["CLOCK_SKEW", "NOT_FULLY_VERIFIABLE"]);
}

// --- git ---

#[test]
fn the_state_of_the_pm_repository() {
    let world = Checked::new();
    let codes = || world.verify(&[])["warnings"][0]["code"].clone();
    assert_eq!(codes(), Value::Null);
    world.ok(&["story", "new", "S"]);
    assert_eq!(codes(), "UNCOMMITTED_CHANGES");
    world.save();
    assert_eq!(codes(), Value::Null);
    fs::remove_dir_all(world.file(".git")).unwrap();
    assert_eq!(codes(), "PM_NOT_IN_GIT");
}

#[test]
fn remotes_of_local_paths() {
    let world = Checked::new();
    git(
        &world.code(),
        &[
            "remote",
            "set-url",
            "origin",
            "https://user:secret@example.com/fork",
        ],
    );
    world.save();
    let report = world.verify(&[]);
    assert_eq!(report["warnings"][0]["code"], "REMOTE_MISMATCH");
    assert!(!report.to_string().contains("secret"));
    // One matching remote is enough.
    git(
        &world.code(),
        &["remote", "add", "upstream", "git@example.com:core.git/"],
    );
    world.assert(&[], &[]);
    fs::rename(world.code(), world.dir.path().join("moved")).unwrap();
    world.assert(&[], &["REPO_UNAVAILABLE"]);
}

#[test]
fn linked_commits_and_tags_must_exist() {
    let world = Checked::new();
    let hash = commit(&world.code());
    git(&world.code(), &["tag", "v1"]);
    world.put_link("commit", &hash);
    world.put_link("release", &hash);
    world.assert_with(&["--repos"], &[], &[]);
    git(&world.code(), &["tag", "-d", "v1"]);
    world.put_link("commit", &"1".repeat(hash.len()));
    world.assert_with(&["--repos"], &["COMMIT_MISSING", "COMMIT_MISSING"], &[]);
    // Only the superseded link is missing now, as after a rebase.
    git(&world.code(), &["tag", "v1"]);
    world.put_link("commit", &hash);
    world.assert_with(&["--repos"], &[], &["COMMIT_MISSING"]);
    // Without the option the code repository does not matter.
    world.assert(&[], &[]);
    fs::remove_file(world.file(".milepost/local.json")).unwrap();
    world.assert(&[], &[]);
    world.assert_with(&["--repos"], &[], &["REPO_UNAVAILABLE"]);
}

#[test]
fn releases_must_have_contained_the_commit() {
    let world = Checked::new();
    let old = commit(&world.code());
    git(&world.code(), &["tag", "v1"]);
    let new = commit(&world.code());
    world.put_link("commit", &new);
    world.put_link("release", &old);
    let mut prev = world.step("open", "in_progress", &[]);
    for (from, to) in [
        ("in_progress", "review"),
        ("review", "done"),
        ("done", "released"),
    ] {
        prev = world.step(from, to, &[&prev]);
    }
    world.assert(&[], &[]);
    world.assert_with(&["--repos"], &["GUARD_NOT_MET"], &[]);

    let url = format!("file://{}", world.code().display());
    git(
        world.dir.path(),
        &["clone", "-q", "--depth", "1", &url, "shallow"],
    );
    git(
        &world.dir.path().join("shallow"),
        &["fetch", "-q", "--depth", "1", "origin", "tag", "v1"],
    );
    git(
        &world.dir.path().join("shallow"),
        &["remote", "set-url", "origin", "git@example.com:core"],
    );
    world.ok(&["repo", "path", "core", "../shallow"]);
    world.assert_with(&["--repos"], &[], &["NOT_FULLY_VERIFIABLE"]);
}

#[test]
fn rerun_repeats_passed_tests_without_recording() {
    let world = Checked::new();
    let flag = world.dir.path().join("flag");
    fs::write(&flag, "").unwrap();
    commit(&world.code());
    let cmd = format!("test -e '{}'", flag.display());
    world.edit_task(
        "tests",
        &json!([{"id": "unit", "cmd": cmd}, {"id": "never", "cmd": "exit 1"}]),
    );
    world.link("--branch", "main");
    world.ok(&["task", "test", &world.task, "unit"]);
    world.assert_with(&["--rerun"], &[], &[]);
    fs::remove_file(&flag).unwrap();
    world.assert(&[], &[]);
    world.assert_with(&["--rerun"], &["RERUN_FAILED"], &[]);
    let report = world.verify(&["--rerun"]);
    let message = report["errors"][0]["message"].as_str().unwrap();
    assert!(
        message.contains("'unit'") && message.contains("exit code 1"),
        "{message}"
    );
    let events = world.ok(&["show", &world.task])["events"].clone();
    assert_eq!(events.as_array().unwrap().len(), 2);
    assert!(!git(&world.pm(), &["status", "--porcelain"]).contains("events"));
}

#[test]
fn the_report_for_people() {
    let world = Checked::new();
    world.step("open", "in_progress", &[]);
    world.step("open", "cancelled", &[]);
    world.save();
    let mut command = world.command(&["verify"]);
    let args: Vec<_> = command
        .get_args()
        .filter(|arg| *arg != "--json")
        .map(ToOwned::to_owned)
        .collect();
    let output = common::isolated(env!("CARGO_BIN_EXE_milepost"), &world.pm())
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(5));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.starts_with("error: task ")
            && stdout.ends_with("1 error(s), 0 warning(s), 0 forced transition(s)\n"),
        "{stdout}"
    );
    assert!(command.output().unwrap().stderr.is_empty());
}

// --- damaged files ---

/// Whatever is in the files: every damage is reported, and nothing panics.
#[test]
fn damaged_files_never_cause_a_panic() {
    let world = done_with_test("true");
    world.ok(&["repo", "path", "core", "../code"]);
    let pm = PmRepo::open(world.pm()).unwrap();
    let mut files = Vec::new();
    let mut open = vec![world.pm()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() && !path.ends_with(".git") && !path.ends_with("logs") {
                open.push(path);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "json")
            {
                files.push(path);
            }
        }
    }
    assert!(files.len() > 8, "{files:?}");

    for path in files.iter().filter(|path| !path.ends_with("milepost.json")) {
        let original = fs::read(path).unwrap();
        let value: Value = serde_json::from_slice(&original).unwrap();
        // Each with whether it has to be noticed.
        let mut damaged: Vec<(Vec<u8>, bool)> = (0..original.len() - 2)
            .step_by(original.len() / 5 + 1)
            .map(|length| (original[..length].to_vec(), true))
            .collect();
        for key in value.as_object().unwrap().keys() {
            for replacement in [json!(null), json!(-1), json!({"a": []})] {
                let mut changed = value.clone();
                changed[key] = replacement;
                let noticed = ["schema", "id", "type"].contains(&key.as_str());
                damaged.push((changed.to_string().into_bytes(), noticed));
            }
        }
        for (content, noticed) in damaged {
            fs::write(path, &content).unwrap();
            let snapshot = pm.load();
            let _ = Projection::new(&snapshot);
            let configuration = pm.repos().is_err() || pm.local_config().is_err();
            assert!(
                !noticed || configuration || !snapshot.problems.is_empty(),
                "{}: {}",
                path.display(),
                String::from_utf8_lossy(&content)
            );
        }
        // The complete check calls git, so it only gets one damage per file.
        let report = verify(&pm, Options::default()).unwrap();
        assert!(!report.errors.is_empty(), "{}", path.display());
        fs::write(path, original).unwrap();
    }
    assert!(verify(&pm, Options::default()).unwrap().errors.is_empty());
}
