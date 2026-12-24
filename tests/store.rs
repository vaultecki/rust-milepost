//! Phase 1: finding, reading and writing a PM repository.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use milepost::model::*;
use milepost::store::*;
use serde_json::{Value, json};
use tempfile::TempDir;

const TASK: &str = "0193a5c2-7d4e-7b8a-9a0e-5c2b7e1d6f34";
const STORY: &str = "0193a5c0-7d4e-7b8a-9a0e-5c2b7e1d6f34";
const OTHER: &str = "0193a5c1-7d4e-7b8a-9a0e-5c2b7e1d6f34";
const EVENT: &str = "0193a5d0-7d4e-7b8a-9a0e-5c2b7e1d6f34";

fn id(text: &str) -> Id {
    text.parse().unwrap()
}

fn put(root: &Path, path: &str, content: impl AsRef<[u8]>) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn put_json(root: &Path, path: &str, value: &Value) {
    put(root, path, value.to_string());
}

fn pm() -> (TempDir, PmRepo) {
    let dir = tempfile::tempdir().unwrap();
    put_json(
        dir.path(),
        "milepost.json",
        &json!({"schema": 1, "name": "test"}),
    );
    let repo = PmRepo::open(dir.path()).unwrap();
    (dir, repo)
}

/// The example from section 8.3.
fn task_json() -> Value {
    json!({
        "schema": 1, "id": TASK, "type": "code", "story": STORY,
        "title": "Feature A", "description": "Markdown", "repo": "core",
        "depends_on": [OTHER],
        "contracts": ["contracts/feature-a/user.schema.json"],
        "tests": [{"id": "contract", "cmd": "make test-contract", "timeout": 120}]
    })
}

/// The example from section 9.1.
fn workflow_json() -> Value {
    json!({
        "schema": 1, "type": "code", "initial": "open",
        "states": {
            "open": {}, "in_progress": {}, "review": {},
            "done": {"final": "success"}, "released": {"final": "success"},
            "cancelled": {"final": "cancelled"}
        },
        "transitions": [
            {"from": "open", "to": "in_progress", "guards": ["deps_done"]},
            {"from": "in_progress", "to": "review", "guards": ["has_commit"]},
            {"from": "review", "to": "in_progress"},
            {"from": "review", "to": "done", "guards": ["tests_pass"]},
            {"from": "done", "to": "released", "guards": ["has_release"]},
            {"from": "done", "to": "in_progress"},
            {"from": "cancelled", "to": "open"},
            {"from": "*", "to": "cancelled"}
        ]
    })
}

fn event_json(extra: Value) -> Value {
    let mut event = json!({"schema": 1, "id": EVENT, "at": 1795810500, "by": "agent:claude"});
    event
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    event
}

fn with(mut value: Value, pointer: &str, new: Value) -> Value {
    if let Some(target) = value.pointer_mut(pointer) {
        *target = new;
    } else {
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        value.pointer_mut(parent).unwrap()[key] = new;
    }
    value
}

fn without(mut value: Value, key: &str) -> Value {
    value.as_object_mut().unwrap().remove(key).unwrap();
    value
}

fn parse_json<T: FileFormat>(value: &Value) -> Result<T, FormatError> {
    parse(value.to_string().as_bytes())
}

/// Asserts that `value` is rejected with a violation at `field`.
fn assert_invalid<T: FileFormat + std::fmt::Debug>(value: &Value, field: &str) {
    match parse_json::<T>(value) {
        Err(FormatError::Invalid(violations)) => assert!(
            violations.iter().any(|v| v.field == field),
            "expected a violation at {field:?}, got {violations:?}"
        ),
        other => panic!("expected {value} to be invalid, got {other:?}"),
    }
}

// --- finding the PM repository ---

#[test]
fn option_wins_over_variable_and_parents() {
    let ((a, _), (b, _), (c, _)) = (pm(), pm(), pm());
    let find = |option, env| find_pm_root(option, env, c.path()).unwrap();
    assert_eq!(find(Some(a.path()), Some(b.path().as_os_str())), a.path());
    assert_eq!(find(None, Some(b.path().as_os_str())), b.path());
    assert_eq!(find(None, Some(OsStr::new(""))), c.path());
    assert_eq!(find(None, None), c.path());
}

#[test]
fn parents_are_searched_upwards() {
    let (dir, _) = pm();
    let deep = dir.path().join("tasks/a/b");
    fs::create_dir_all(&deep).unwrap();
    assert_eq!(find_pm_root(None, None, &deep).unwrap(), dir.path());
}

#[test]
fn relative_locations_are_relative_to_the_current_directory() {
    let (dir, _) = pm();
    let sub = dir.path().join("sub");
    fs::create_dir(&sub).unwrap();
    let root = find_pm_root(Some(Path::new("..")), None, &sub).unwrap();
    assert_eq!(
        root.canonicalize().unwrap(),
        dir.path().canonicalize().unwrap()
    );
}

#[test]
fn a_similar_directory_without_marker_does_not_count() {
    let dir = tempfile::tempdir().unwrap();
    for sub in ["tasks", "stories", "workflows"] {
        fs::create_dir(dir.path().join(sub)).unwrap();
    }
    let message = find_pm_root(None, None, dir.path())
        .unwrap_err()
        .to_string();
    assert!(
        message.contains("--pm") && message.contains("MILEPOST_PM"),
        "{message}"
    );
}

#[test]
fn an_explicit_location_without_marker_has_no_fallback() {
    let (pm_dir, _) = pm();
    let empty = tempfile::tempdir().unwrap();
    let env = Some(pm_dir.path().as_os_str());
    assert!(matches!(
        find_pm_root(Some(empty.path()), env, pm_dir.path()),
        Err(PmNotFound::NoMarker { origin: "--pm", .. })
    ));
    assert!(matches!(
        find_pm_root(None, Some(empty.path().as_os_str()), pm_dir.path()),
        Err(PmNotFound::NoMarker {
            origin: "MILEPOST_PM",
            ..
        })
    ));
}

// --- file formats ---

#[test]
fn examples_from_the_specification_are_valid() {
    let task: Task = parse_json(&task_json()).unwrap();
    assert_eq!(serde_json::to_value(&task).unwrap(), task_json());
    let workflow: Workflow = parse_json(&workflow_json()).unwrap();
    assert_eq!(serde_json::to_value(&workflow).unwrap(), workflow_json());

    let hash = format!("sha256:{}", "0".repeat(64));
    for extra in [
        json!({"type": "transition", "from": "review", "to": "done", "prev": [OTHER], "evidence": [TASK]}),
        json!({"type": "transition", "from": "open", "to": "done", "prev": [], "forced": true, "reason": "urgent"}),
        json!({"type": "comment", "text": "Markdown"}),
        json!({"type": "link", "kind": "branch", "value": "feature-a", "commit": "9fceb02"}),
        json!({"type": "test_run", "test": "contract", "commit": "9fceb02", "test_hash": hash,
               "contracts_hash": hash, "result": "pass", "exit_code": 0, "duration": 42}),
        json!({"type": "test_run", "test": "contract", "commit": "9fceb02", "test_hash": hash,
               "contracts_hash": null, "result": "error", "duration": 0, "message": "no worktree"}),
    ] {
        let value = event_json(extra);
        let event: Event = parse_json(&value).unwrap();
        assert_eq!(serde_json::to_value(&event).unwrap(), value);
    }
}

#[test]
fn optional_task_fields_have_defaults() {
    let mut value = task_json();
    for key in ["description", "depends_on", "contracts", "tests"] {
        value = without(value, key);
    }
    let task: Task = parse_json(&value).unwrap();
    assert!(task.description.is_empty() && task.depends_on.is_empty());
    assert!(task.contracts.is_empty() && task.tests.is_empty());
}

/// The rule must hold for every file type.
#[test]
fn unknown_fields_are_ignored_and_newer_versions_rejected() {
    fn check<T: FileFormat + std::fmt::Debug>(valid: Value) {
        let unknown = with(valid.clone(), "/from_the_future", json!({"a": 1}));
        parse_json::<T>(&unknown).unwrap();

        // The newer version is reported even if everything else changed too.
        for newer in [
            with(valid.clone(), "/schema", json!(2)),
            json!({"schema": 2}),
        ] {
            let error = parse_json::<T>(&newer).unwrap_err();
            assert!(
                matches!(&error, FormatError::UnsupportedVersion { .. }),
                "{error}"
            );
            let message = error.to_string();
            assert!(
                message.contains("/schema") && message.contains("expected 1"),
                "{message}"
            );
        }
        assert_invalid::<T>(&with(valid.clone(), "/schema", json!(0)), "/schema");
        assert_invalid::<T>(&with(valid.clone(), "/schema", json!("1")), "/schema");
        assert_invalid::<T>(&without(valid, "schema"), "");
    }
    check::<Marker>(json!({"schema": 1, "name": "x"}));
    check::<Repos>(json!({"schema": 1, "repos": {"core": "git@example.com:core.git"}}));
    check::<LocalConfig>(json!({"schema": 1, "paths": {"core": "../core"}, "default_timeout": 5}));
    check::<Milestone>(json!({"schema": 1, "id": TASK, "title": "1.0"}));
    check::<Story>(json!({"schema": 1, "id": STORY, "milestone": OTHER, "title": "A"}));
    check::<Task>(task_json());
    check::<Workflow>(workflow_json());
    check::<Event>(event_json(json!({"type": "comment", "text": "x"})));
}

#[test]
fn invalid_tasks() {
    let tests = |tests: Value| with(task_json(), "/tests", tests);
    assert_invalid::<Task>(
        &tests(json!([{"id": "a", "cmd": "x", "timeout": 0}])),
        "/tests/0/timeout",
    );
    assert_invalid::<Task>(
        &tests(json!([{"id": "a", "cmd": "x", "timeout": 1.5}])),
        "/tests/0/timeout",
    );
    // Larger numbers have no exact canonical form.
    let huge = json!([{"id": "a", "cmd": "x", "timeout": 1u64 << 53}]);
    assert_invalid::<Task>(&tests(huge), "/tests/0/timeout");
    assert_invalid::<Task>(
        &tests(json!([{"id": "a", "cmd": "x"}, {"id": "b", "cmd": "x"}, {"id": "a", "cmd": "y"}])),
        "/tests/2/id",
    );
    for path in [
        "contracts/../milepost.json",
        "/etc/passwd",
        "schemas/a.schema.json",
    ] {
        assert_invalid::<Task>(
            &with(task_json(), "/contracts", json!([path])),
            "/contracts/0",
        );
    }
    assert_invalid::<Task>(&with(task_json(), "/type", json!("../../evil")), "/type");
    assert_invalid::<Task>(&with(task_json(), "/id", json!("not-a-uuid")), "/id");
    for key in ["id", "type", "story", "title", "repo"] {
        assert_invalid::<Task>(&without(task_json(), key), "");
    }
}

#[test]
fn invalid_workflows() {
    let rule = |rule: Value| with(workflow_json(), "/transitions/0", rule);
    assert_invalid::<Workflow>(
        &rule(json!({"from": "open", "to": "review", "guards": ["is_sunny"]})),
        "/transitions/0/guards/0",
    );
    assert_invalid::<Workflow>(
        &rule(json!({"from": "nowhere", "to": "review"})),
        "/transitions/0/from",
    );
    assert_invalid::<Workflow>(
        &rule(json!({"from": "open", "to": "nowhere"})),
        "/transitions/0/to",
    );
    assert_invalid::<Workflow>(
        &rule(json!({"from": "open", "to": "*"})),
        "/transitions/0/to",
    );
    // Same pair as the rule at index 2, although the guards differ.
    assert_invalid::<Workflow>(
        &rule(json!({"from": "review", "to": "in_progress", "guards": ["has_commit"]})),
        "/transitions/2",
    );
    assert_invalid::<Workflow>(
        &with(workflow_json(), "/initial", json!("nowhere")),
        "/initial",
    );
    assert_invalid::<Workflow>(
        &with(workflow_json(), "/initial", json!(["open", "review"])),
        "/initial",
    );
    assert_invalid::<Workflow>(
        &with(workflow_json(), "/states/done", json!({"final": "maybe"})),
        "/states/done/final",
    );
}

#[test]
fn a_second_initial_key_is_not_dropped_silently() {
    let text = workflow_json().to_string().replace(
        r#""initial":"open""#,
        r#""initial":"open","initial":"review""#,
    );
    let error = parse::<Workflow>(text.as_bytes()).unwrap_err().to_string();
    assert!(error.contains("duplicate field `initial`"), "{error}");
}

#[test]
fn invalid_events() {
    let transition = json!({"type": "transition", "from": "a", "to": "b", "prev": []});
    let forced = with(transition.clone(), "/forced", json!(true));
    let hash = format!("sha256:{}", "0".repeat(64));
    let run = json!({"type": "test_run", "test": "a", "commit": "c", "test_hash": hash,
                     "contracts_hash": null, "result": "error", "duration": 1, "message": "m"});
    for (extra, field) in [
        (json!({"type": "party"}), "/type"),
        (without(transition.clone(), "prev"), ""),
        (with(transition, "/prev", json!([OTHER, OTHER])), "/prev"),
        (forced.clone(), ""),
        (with(forced.clone(), "/reason", json!("")), "/reason"),
        (
            with(with(forced, "/reason", json!("r")), "/evidence", json!([])),
            "/evidence",
        ),
        (
            json!({"type": "link", "kind": "tag", "value": "v1", "commit": "c"}),
            "/kind",
        ),
        (
            json!({"type": "link", "kind": "branch", "value": "main"}),
            "",
        ),
        (without(run.clone(), "message"), ""),
        (with(run.clone(), "/exit_code", json!(1)), "/exit_code"),
        (with(run, "/test_hash", json!("md5:0")), "/test_hash"),
    ] {
        assert_invalid::<Event>(&event_json(extra), field);
    }
}

// --- reading and writing the repository ---

#[test]
fn missing_configuration_means_defaults() {
    let (_dir, repo) = pm();
    let config = repo.local_config().unwrap();
    assert_eq!((config.default_timeout, config.actor), (60, None));
    assert!(repo.repos().unwrap().repos.is_empty());
    let snapshot = repo.load();
    assert!(snapshot.tasks.is_empty() && snapshot.problems.is_empty());
}

#[test]
fn broken_configuration_is_an_error() {
    let (dir, repo) = pm();
    put(dir.path(), ".milepost/local.json", "{");
    put_json(dir.path(), "repos.json", &json!({"schema": 2, "repos": {}}));
    for error in [repo.local_config().unwrap_err(), repo.repos().unwrap_err()] {
        assert!(matches!(&error, StoreError::Format { .. }), "{error}");
        assert!(
            error
                .to_string()
                .contains(&dir.path().display().to_string())
        );
    }
    put_json(
        dir.path(),
        ".milepost/local.json",
        &json!({"schema": 1, "default_timeout": 0}),
    );
    assert!(repo.local_config().is_err());
}

#[test]
fn a_broken_marker_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "milepost.json", "[]");
    assert!(matches!(
        PmRepo::open(dir.path()),
        Err(StoreError::Format { .. })
    ));
}

#[test]
fn everything_written_can_be_loaded() {
    let (dir, repo) = pm();
    let task: Task = parse_json(&task_json()).unwrap();
    let story: Story =
        parse_json(&json!({"schema": 1, "id": STORY, "milestone": OTHER, "title": "A"})).unwrap();
    let milestone: Milestone =
        parse_json(&json!({"schema": 1, "id": OTHER, "title": "1.0"})).unwrap();

    repo.write_task(&task).unwrap();
    repo.write_story(&story).unwrap();
    repo.write_milestone(&milestone).unwrap();
    put_json(dir.path(), "workflows/code.json", &workflow_json());
    let comment =
        |text: &str| Event::new("daniel", EventKind::Comment(Comment { text: text.into() }));
    let events = [comment("one"), comment("two")];
    for event in events.iter().rev() {
        repo.append_event(task.id, event).unwrap();
    }

    let snapshot = repo.load();
    assert!(snapshot.problems.is_empty(), "{:?}", snapshot.problems);
    assert_eq!(snapshot.tasks[&task.id].task, task);
    assert_eq!(snapshot.tasks[&task.id].events, events);
    assert_eq!(snapshot.stories[&story.id], story);
    assert_eq!(snapshot.milestones[&milestone.id], milestone);
    assert!(snapshot.workflows.contains_key("code"));
}

#[test]
fn invalid_values_are_never_written() {
    let (dir, repo) = pm();
    let mut task: Task = parse_json(&task_json()).unwrap();
    task.tests[0].timeout = Some(0);
    assert!(matches!(
        repo.write_task(&task),
        Err(StoreError::Rejected { .. })
    ));
    assert!(!dir.path().join("tasks").exists());
}

#[test]
fn changing_configuration_keeps_unknown_fields() {
    let (dir, repo) = pm();
    put_json(
        dir.path(),
        "repos.json",
        &json!({"schema": 1, "zeta": [1], "repos": {"web": "u1"}, "alpha": 2}),
    );
    assert!(repo.add_repo("core", "u2").unwrap());
    assert!(!repo.add_repo("web", "u3").unwrap());
    let text = fs::read_to_string(dir.path().join("repos.json")).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap(),
        json!({"schema": 1, "zeta": [1], "repos": {"web": "u1", "core": "u2"}, "alpha": 2})
    );
    // The order stays as well, which keeps git diffs small.
    assert!(text.find("zeta") < text.find("alpha"));

    // Missing files and sections are created.
    repo.set_local_path("core", "/src/a").unwrap();
    repo.set_local_path("core", "/src/b").unwrap();
    assert_eq!(
        repo.local_config().unwrap().paths["core"],
        Path::new("/src/b")
    );
    put_json(
        dir.path(),
        ".milepost/local.json",
        &json!({"schema": 1, "actor": "daniel"}),
    );
    repo.set_local_path("core", "/src/c").unwrap();
    let config = repo.local_config().unwrap();
    assert_eq!(config.paths["core"], Path::new("/src/c"));
    assert_eq!(config.actor.as_deref(), Some("daniel"));

    // Broken files are reported and left alone.
    put(dir.path(), "repos.json", "{");
    assert!(matches!(
        repo.add_repo("x", "y"),
        Err(StoreError::Format { .. })
    ));
    assert_eq!(fs::read(dir.path().join("repos.json")).unwrap(), b"{");
}

#[test]
fn init_creates_a_complete_repository_once() {
    let dir = tempfile::tempdir().unwrap();
    let repo = PmRepo::init(dir.path(), "demo").unwrap();
    assert_eq!(repo.name(), "demo");
    let snapshot = repo.load();
    assert!(snapshot.problems.is_empty(), "{:?}", snapshot.problems);
    let kinds: Vec<_> = snapshot.workflows.keys().collect();
    assert_eq!(kinds, ["code", "doc", "test"]);
    assert_eq!(
        serde_json::to_value(&snapshot.workflows["code"]).unwrap(),
        workflow_json()
    );
    let ignore = fs::read_to_string(dir.path().join(".gitignore")).unwrap();
    assert_eq!(ignore, ".milepost/\n*.tmp\n");

    let error = PmRepo::init(dir.path(), "other").unwrap_err();
    assert!(matches!(error, InitError::AlreadyInitialized(_)), "{error}");
    assert_eq!(PmRepo::open(dir.path()).unwrap().name(), "demo");
}

#[test]
fn init_keeps_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), ".gitignore", "target\n*.tmp");
    let own = with(workflow_json(), "/transitions", json!([]));
    put_json(dir.path(), "workflows/code.json", &own);
    let repo = PmRepo::init(dir.path(), "demo").unwrap();
    let ignore = fs::read_to_string(dir.path().join(".gitignore")).unwrap();
    assert_eq!(ignore, "target\n*.tmp\n.milepost/\n");
    assert!(repo.load().workflows["code"].transitions.is_empty());
}

#[test]
fn existing_events_are_never_overwritten() {
    let (dir, repo) = pm();
    put_json(dir.path(), &format!("tasks/{TASK}/task.json"), &task_json());
    let mut event = Event::new(
        "a",
        EventKind::Comment(Comment {
            text: "first".into(),
        }),
    );
    repo.append_event(id(TASK), &event).unwrap();
    event.by = "b".into();
    assert!(matches!(
        repo.append_event(id(TASK), &event),
        Err(StoreError::EventExists { .. })
    ));
    let events = &repo.load().tasks[&id(TASK)].events;
    assert_eq!((events.len(), events[0].by.as_str()), (1, "a"));
}

#[test]
fn events_need_an_existing_task() {
    let (dir, repo) = pm();
    let event = Event::new("a", EventKind::Comment(Comment { text: "x".into() }));
    assert!(matches!(
        repo.append_event(id(TASK), &event),
        Err(StoreError::TaskNotFound(_))
    ));
    assert!(!dir.path().join("tasks").exists());
}

#[test]
fn leftovers_of_interrupted_writes_are_ignored() {
    let (dir, repo) = pm();
    put_json(dir.path(), &format!("tasks/{TASK}/task.json"), &task_json());
    put(
        dir.path(),
        &format!("tasks/{TASK}/task.{OTHER}.tmp"),
        "{\"sche",
    );
    put(
        dir.path(),
        &format!("tasks/{TASK}/events/{EVENT}.{OTHER}.tmp"),
        "{\"sche",
    );
    let snapshot = repo.load();
    assert!(snapshot.problems.is_empty(), "{:?}", snapshot.problems);
    let record = &snapshot.tasks[&id(TASK)];
    assert!(record.events.is_empty() && record.events_complete());
}

#[test]
fn broken_files_are_all_reported_and_the_rest_stays_usable() {
    let (dir, repo) = pm();
    let root = dir.path();
    put_json(root, &format!("tasks/{TASK}/task.json"), &task_json());
    let good = event_json(json!({"type": "comment", "text": "x"}));
    let broken = [
        format!("tasks/{TASK}/events/{OTHER}.json"), // id differs from the name
        format!("tasks/{TASK}/events/{STORY}.json"), // truncated
        format!("tasks/{TASK}/events/note.json"),    // not a UUID
        format!("tasks/{OTHER}/task.json"),          // belongs to another directory
        format!("stories/{STORY}/story.json"),       // not UTF-8
        "workflows/doc.json".to_owned(),             // type differs from the name
    ];
    put_json(root, &format!("tasks/{TASK}/events/{EVENT}.json"), &good);
    put_json(root, &broken[0], &good);
    put(root, &broken[1], &good.to_string()[..20]);
    put_json(root, &broken[2], &good);
    put_json(root, &broken[3], &task_json());
    put(root, &broken[4], [0xff, 0xfe]);
    put_json(root, &broken[5], &workflow_json());
    fs::create_dir_all(root.join("milestones/release-1")).unwrap();
    fs::create_dir_all(root.join(format!("milestones/{OTHER}"))).unwrap();

    let snapshot = repo.load();
    let messages: Vec<String> = snapshot.problems.iter().map(ToString::to_string).collect();
    let extra = [
        "milestones/release-1".to_owned(),
        format!("milestones/{OTHER}/milestone.json"),
    ];
    for path in broken.iter().chain(&extra) {
        let path = root.join(path).display().to_string();
        assert!(
            messages.iter().any(|m| m.contains(&path)),
            "{path} not in {messages:#?}"
        );
    }
    assert_eq!(messages.len(), broken.len() + extra.len(), "{messages:#?}");

    let record = &snapshot.tasks[&id(TASK)];
    assert_eq!(record.events.len(), 1);
    let mut unreadable: Vec<_> = broken[..3].iter().map(|path| root.join(path)).collect();
    unreadable.sort();
    assert_eq!(record.unreadable_events, unreadable);
}

#[test]
fn contracts_must_be_regular_files_without_symlinks() {
    let (dir, _) = pm();
    let root = dir.path();
    put(root, "contracts/a/user.schema.json", "a");
    put(root, "contracts/b/user.schema.json", "b");
    let content = |path| fs::read(resolve_contract(root, path).unwrap()).unwrap();
    assert_eq!(content("contracts/a/user.schema.json"), b"a");
    assert_eq!(content("contracts/b/user.schema.json"), b"b");

    let resolve = |path| resolve_contract(root, path).unwrap_err();
    assert!(matches!(
        resolve("contracts/../milepost.json"),
        ContractError::Path { .. }
    ));
    assert!(matches!(
        resolve("milepost.json"),
        ContractError::Path { .. }
    ));
    assert!(matches!(
        resolve("contracts/a"),
        ContractError::NotAFile { .. }
    ));
    assert!(matches!(
        resolve("contracts/missing.json"),
        ContractError::Io { .. }
    ));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(root.join("milepost.json"), root.join("contracts/link.json")).unwrap();
        symlink(root.join("contracts/a"), root.join("contracts/dir")).unwrap();
        for path in ["contracts/link.json", "contracts/dir/user.schema.json"] {
            assert!(
                matches!(resolve(path), ContractError::Symlink { .. }),
                "{path}"
            );
        }
    }
}
