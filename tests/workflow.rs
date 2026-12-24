//! Phase 2: state machine, guards, event chains and derived state.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use milepost::model::*;
use milepost::projection::*;
use milepost::store::*;
use milepost::workflow::*;
use serde_json::json;

/// A linear history: every commit contains the ones with a smaller number.
struct Linear;

impl CommitGraph for Linear {
    fn is_ancestor(
        &self,
        repo: &str,
        ancestor: &str,
        descendant: &str,
    ) -> Result<bool, CommitGraphError> {
        assert_eq!(repo, "core");
        let number = |commit: &str| {
            let digits = commit.strip_prefix('c').and_then(|n| n.parse::<u32>().ok());
            digits.ok_or_else(|| CommitGraphError(format!("unknown commit {commit}")))
        };
        Ok(number(ancestor)? <= number(descendant)?)
    }
}

/// A PM repository in memory with controlled event times.
struct World {
    snapshot: Snapshot,
    now: u64,
}

impl World {
    fn new() -> Self {
        let workflow = json!({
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
                {"from": "*", "to": "cancelled"}
            ]
        });
        let workflow = parse(workflow.to_string().as_bytes()).unwrap();
        Self {
            snapshot: Snapshot {
                workflows: BTreeMap::from([("code".to_owned(), workflow)]),
                ..Snapshot::default()
            },
            now: 1000,
        }
    }

    fn milestone(&mut self) -> Id {
        let id = Id::generate();
        let milestone = Milestone {
            schema: 1,
            id,
            title: "M".into(),
            description: String::new(),
        };
        self.snapshot.milestones.insert(id, milestone);
        id
    }

    fn story(&mut self, milestone: Option<Id>) -> Id {
        let id = Id::generate();
        let story = Story {
            schema: 1,
            id,
            milestone,
            title: "S".into(),
            description: String::new(),
        };
        self.snapshot.stories.insert(id, story);
        id
    }

    fn task(&mut self, story: Id, depends_on: &[Id]) -> Id {
        let id = Id::generate();
        let task = Task {
            schema: 1,
            id,
            kind: "code".into(),
            story,
            title: "T".into(),
            description: String::new(),
            repo: "core".into(),
            depends_on: depends_on.to_vec(),
            contracts: Vec::new(),
            tests: Vec::new(),
        };
        self.snapshot
            .tasks
            .insert(id, TaskRecord::new(task, Vec::new()));
        id
    }

    fn lone_task(&mut self) -> Id {
        let story = self.story(None);
        self.task(story, &[])
    }

    fn add_at(&mut self, task: Id, at: u64, kind: EventKind) -> Id {
        let mut event = Event::new("test", kind);
        event.at = at;
        let id = event.id;
        let record = self.edit(task);
        record.events.push(event);
        record.events.sort_by_key(Event::sort_key);
        id
    }

    fn add(&mut self, task: Id, kind: EventKind) -> Id {
        self.now += 1;
        self.add_at(task, self.now, kind)
    }

    fn link(&mut self, task: Id, kind: LinkKind, commit: &str) -> Id {
        let value = "ref".to_owned();
        self.add(
            task,
            EventKind::Link(Link {
                kind,
                value,
                commit: commit.into(),
            }),
        )
    }

    /// Stores a transition without any checks, like a git merge would.
    fn raw(&mut self, task: Id, from: &str, to: &str, prev: &[Id]) -> Id {
        self.add(task, transition(from, to, prev))
    }

    fn plan(&self, task: Id, to: &str, reason: Option<&str>) -> Result<Transition, MoveError> {
        let force = reason.map(|reason| Force { reason });
        let request = MoveRequest { task, to, force };
        plan_move(&self.snapshot, &self.project(), &Linear, request)
    }

    fn go(&mut self, task: Id, to: &str) -> Result<Id, MoveError> {
        let transition = self.plan(task, to, None)?;
        Ok(self.add(task, EventKind::Transition(transition)))
    }

    fn force(&mut self, task: Id, to: &str) -> Id {
        let transition = self.plan(task, to, Some("because")).unwrap();
        self.add(task, EventKind::Transition(transition))
    }

    /// Moves a task along the regular path into a final state.
    fn finish(&mut self, task: Id) {
        self.go(task, "in_progress").unwrap();
        self.link(task, LinkKind::Commit, "c1");
        self.go(task, "review").unwrap();
        self.go(task, "done").unwrap();
    }

    fn project(&self) -> Projection {
        Projection::new(&self.snapshot)
    }

    fn derived(&self, task: Id) -> TaskProjection {
        self.project().tasks.remove(&task).unwrap()
    }

    fn state(&self, task: Id) -> String {
        self.derived(task).state.unwrap()
    }

    fn edit(&mut self, task: Id) -> &mut TaskRecord {
        self.snapshot.tasks.get_mut(&task).unwrap()
    }
}

fn transition(from: &str, to: &str, prev: &[Id]) -> EventKind {
    EventKind::Transition(Transition {
        from: from.into(),
        to: to.into(),
        prev: prev.to_vec(),
        evidence: None,
        forced: false,
        reason: None,
    })
}

fn failures(error: MoveError) -> Vec<(Guard, GuardFailureReason)> {
    match error {
        MoveError::GuardsFailed { failures, .. } => {
            failures.into_iter().map(|f| (f.guard, f.reason)).collect()
        }
        other => panic!("expected failed guards, got {other:?}"),
    }
}

// --- transitions ---

#[test]
fn regular_path_builds_a_linear_chain() {
    let mut world = World::new();
    let task = world.lone_task();
    assert_eq!(world.state(task), "open");
    assert_eq!(world.derived(task).category, Some(Category::Todo));

    let first = world.go(task, "in_progress").unwrap();
    assert_eq!(world.derived(task).category, Some(Category::Active));
    world.link(task, LinkKind::Commit, "c1");
    let next = world.plan(task, "review", None).unwrap();
    assert_eq!(
        (next.from.as_str(), next.prev),
        ("in_progress", vec![first])
    );
    world.go(task, "review").unwrap();
    let last = world.go(task, "done").unwrap();

    let derived = world.derived(task);
    assert_eq!(derived.state.as_deref(), Some("done"));
    assert_eq!(derived.category, Some(Category::Done));
    assert_eq!(derived.chain.heads, [last]);
    assert!(!derived.chain.is_conflict());
    assert!(derived.chain.missing_prev.is_empty() && derived.chain.cycles.is_empty());
}

#[test]
fn final_states_can_be_left_again() {
    let mut world = World::new();
    let task = world.lone_task();
    world.finish(task);
    world.go(task, "in_progress").unwrap();
    assert_eq!(world.derived(task).category, Some(Category::Active));
    world.go(task, "cancelled").unwrap();
    assert_eq!(world.derived(task).category, Some(Category::Cancelled));
}

#[test]
fn invalid_transitions() {
    let mut world = World::new();
    let task = world.lone_task();
    assert_eq!(
        world.plan(task, "done", None),
        Err(MoveError::InvalidTransition {
            from: "open".into(),
            to: "done".into(),
            allowed: vec!["cancelled".into(), "in_progress".into()],
        })
    );
    assert!(matches!(
        world.plan(task, "nowhere", None),
        Err(MoveError::UnknownState { .. })
    ));
    let unknown = Id::generate();
    assert_eq!(
        world.plan(unknown, "done", None),
        Err(MoveError::TaskNotFound(unknown))
    );

    // The wildcard covers every state except its own target.
    world.go(task, "cancelled").unwrap();
    assert!(matches!(
        world.plan(task, "cancelled", None),
        Err(MoveError::InvalidTransition { .. })
    ));
}

#[test]
fn an_exact_rule_takes_precedence_over_the_wildcard() {
    let mut world = World::new();
    let task = world.lone_task();
    let rule = TransitionRule {
        from: "open".into(),
        to: "cancelled".into(),
        guards: vec![Guard::HasCommit],
    };
    world
        .snapshot
        .workflows
        .get_mut("code")
        .unwrap()
        .transitions
        .push(rule);
    let error = world.plan(task, "cancelled", None).unwrap_err();
    assert_eq!(
        failures(error),
        [(Guard::HasCommit, GuardFailureReason::NoCommit)]
    );
}

#[test]
fn force_skips_guards_but_not_the_workflow() {
    let mut world = World::new();
    let task = world.lone_task();
    world.go(task, "in_progress").unwrap();
    assert!(world.plan(task, "review", None).is_err());

    let forced = world.plan(task, "review", Some("hotfix")).unwrap();
    assert!(forced.forced && forced.evidence.is_none());
    assert_eq!(forced.reason.as_deref(), Some("hotfix"));

    assert_eq!(
        world.plan(task, "review", Some(" ")),
        Err(MoveError::MissingReason)
    );
    assert!(matches!(
        world.plan(task, "released", Some("hotfix")),
        Err(MoveError::InvalidTransition { .. })
    ));
}

#[test]
fn moves_need_a_workflow_and_readable_events() {
    let mut world = World::new();
    let task = world.lone_task();
    let path = std::path::PathBuf::from("events/broken.json");
    world.edit(task).unreadable_events.push(path.clone());
    assert_eq!(world.derived(task).state, None);
    let error = world.plan(task, "cancelled", Some("x")).unwrap_err();
    assert!(error.to_string().contains("events/broken.json"), "{error}");
    assert_eq!(
        error,
        MoveError::EventsUnreadable {
            task,
            paths: vec![path]
        }
    );

    let task = world.lone_task();
    world.edit(task).task.kind = "doc".into();
    assert_eq!(world.derived(task).category, None);
    assert_eq!(
        world.plan(task, "cancelled", None),
        Err(MoveError::WorkflowUnavailable("doc".into()))
    );
}

#[test]
fn a_state_the_workflow_no_longer_defines() {
    let mut world = World::new();
    let task = world.lone_task();
    world.raw(task, "open", "testing", &[]);
    let derived = world.derived(task);
    assert_eq!(
        (derived.state.as_deref(), derived.category),
        (Some("testing"), None)
    );
    assert!(world.plan(task, "cancelled", None).is_ok());
    // There may be no way on from here, so force can set any defined state.
    assert!(matches!(
        world.plan(task, "done", None),
        Err(MoveError::InvalidTransition { .. })
    ));
    assert!(matches!(
        world.plan(task, "gone", Some("x")),
        Err(MoveError::UnknownState { .. })
    ));
    world.force(task, "done");
    assert_eq!(world.state(task), "done");
}

// --- guards ---

#[test]
fn deps_done_needs_success_across_stories() {
    let mut world = World::new();
    let (first, second) = (world.lone_task(), world.lone_task());
    let missing = Id::generate();
    let story = world.story(None);
    let task = world.task(story, &[first, second, missing]);
    let unmet = |world: &World| failures(world.plan(task, "in_progress", None).unwrap_err());
    let expected = |ids: &[Id]| {
        [(
            Guard::DepsDone,
            GuardFailureReason::UnmetDependencies(ids.to_vec()),
        )]
    };

    assert_eq!(unmet(&world), expected(&[first, second, missing]));
    world.finish(first);
    world.go(second, "cancelled").unwrap();
    assert_eq!(unmet(&world), expected(&[second, missing]));

    world.edit(task).task.depends_on = vec![first];
    world.go(task, "in_progress").unwrap();
    // Reopening the dependency is visible again right away.
    world.go(first, "in_progress").unwrap();
    assert_eq!(world.derived(task).unmet_dependencies, [first]);
}

#[test]
fn has_commit_accepts_commits_and_branches_but_not_releases() {
    for (kind, accepted) in [
        (LinkKind::Commit, true),
        (LinkKind::Branch, true),
        (LinkKind::Release, false),
    ] {
        let mut world = World::new();
        let task = world.lone_task();
        world.go(task, "in_progress").unwrap();
        world.link(task, kind, "c1");
        assert_eq!(
            world.plan(task, "review", None).is_ok(),
            accepted,
            "{kind:?}"
        );
    }
}

#[test]
fn current_commit_is_the_newest_link_except_releases() {
    let mut world = World::new();
    let task = world.lone_task();
    assert_eq!(world.derived(task).current_commit, None);
    world.link(task, LinkKind::Commit, "c1");
    world.link(task, LinkKind::Branch, "c2");
    world.link(task, LinkKind::Release, "c3");
    assert_eq!(world.derived(task).current_commit.as_deref(), Some("c2"));

    // `at` decides, not the order of creation; the id breaks ties.
    let link = |commit: &str| {
        let value = commit.to_owned();
        EventKind::Link(Link {
            kind: LinkKind::Commit,
            value,
            commit: commit.into(),
        })
    };
    world.add_at(task, 1, link("c4"));
    assert_eq!(world.derived(task).current_commit.as_deref(), Some("c2"));
    world.add_at(task, 9000, link("c5"));
    world.add_at(task, 9000, link("c6"));
    assert_eq!(world.derived(task).current_commit.as_deref(), Some("c6"));
}

#[test]
fn has_release_needs_a_release_with_the_current_commit() {
    let mut world = World::new();
    let task = world.lone_task();
    world.finish(task);
    world.link(task, LinkKind::Commit, "c5");
    let failure = |world: &World| {
        let (guard, reason) = failures(world.plan(task, "released", None).unwrap_err()).remove(0);
        assert_eq!(guard, Guard::HasRelease);
        reason
    };

    assert_eq!(failure(&world), GuardFailureReason::NoRelease);
    world.link(task, LinkKind::Release, "c4");
    assert_eq!(
        failure(&world),
        GuardFailureReason::CommitNotReleased {
            commit: "c5".into(),
            shallow: false
        }
    );
    world.link(task, LinkKind::Release, "gone");
    world.link(task, LinkKind::Release, "c3");
    assert!(matches!(
        failure(&world),
        GuardFailureReason::HistoryUnavailable { .. }
    ));
    world.link(task, LinkKind::Release, "c5");
    assert!(world.plan(task, "released", None).is_ok());

    // A newer commit is not part of the old release.
    world.link(task, LinkKind::Commit, "c6");
    assert!(matches!(
        failure(&world),
        GuardFailureReason::HistoryUnavailable { .. }
    ));
    world.link(task, LinkKind::Release, "c7");
    world.go(task, "released").unwrap();
}

#[test]
fn has_release_without_a_commit_fails() {
    let mut world = World::new();
    let task = world.lone_task();
    world.raw(task, "review", "done", &[]);
    world.link(task, LinkKind::Release, "c1");
    let error = world.plan(task, "released", None).unwrap_err();
    assert_eq!(
        failures(error),
        [(Guard::HasRelease, GuardFailureReason::NoCommit)]
    );
}

/// A task in `review` with the current commit c1 and the tests `a` and `b`.
fn in_review(world: &mut World) -> Id {
    let task = world.lone_task();
    world.go(task, "in_progress").unwrap();
    world.link(task, LinkKind::Commit, "c1");
    world.go(task, "review").unwrap();
    for id in ["a", "b"] {
        let test = TestDef {
            id: id.into(),
            cmd: "make".into(),
            timeout: None,
        };
        world.edit(task).task.tests.push(test);
    }
    task
}

/// A run of the test as it is defined now.
fn run(world: &World, task: Id, test: &str, commit: &str, result: TestResult) -> EventKind {
    let record = &world.snapshot.tasks[&task];
    let definition = record.task.tests.iter().find(|t| t.id == test).unwrap();
    EventKind::TestRun(TestRun {
        test: test.into(),
        commit: commit.into(),
        test_hash: definition.hash(),
        contracts_hash: record.contracts_hash.clone().unwrap(),
        result,
        exit_code: None,
        duration: 1,
        message: None,
    })
}

fn add_run(world: &mut World, task: Id, test: &str, commit: &str, result: TestResult) -> Id {
    let kind = run(world, task, test, commit, result);
    world.add(task, kind)
}

fn statuses(world: &World, task: Id) -> Vec<TestStatus> {
    world
        .derived(task)
        .tests
        .iter()
        .map(|test| test.status)
        .collect()
}

#[test]
fn tests_pass_is_trivial_without_tests() {
    let mut world = World::new();
    let task = in_review(&mut world);
    world.edit(task).task.tests.clear();
    assert_eq!(world.plan(task, "done", None).unwrap().evidence, None);
}

#[test]
fn every_test_must_pass_and_becomes_evidence() {
    let mut world = World::new();
    let task = in_review(&mut world);
    let error = world.plan(task, "done", None).unwrap_err();
    let missing = |test: &str| TestProjection {
        test: test.into(),
        status: TestStatus::Missing,
        event: None,
    };
    let expected = GuardFailureReason::TestsNotPassed(vec![missing("a"), missing("b")]);
    assert_eq!(failures(error), [(Guard::TestsPass, expected)]);

    let a = add_run(&mut world, task, "a", "c1", TestResult::Pass);
    assert_eq!(
        statuses(&world, task),
        [TestStatus::Passed, TestStatus::Missing]
    );
    assert!(world.plan(task, "done", None).is_err());
    let b = add_run(&mut world, task, "b", "c1", TestResult::Pass);
    assert_eq!(
        world.plan(task, "done", None).unwrap().evidence,
        Some(vec![a, b])
    );

    // Neither forced moves nor rules without the guard refer to runs.
    assert_eq!(world.plan(task, "done", Some("x")).unwrap().evidence, None);
    assert_eq!(
        world.plan(task, "in_progress", None).unwrap().evidence,
        None
    );
}

#[test]
fn only_the_newest_run_counts() {
    let mut world = World::new();
    let task = in_review(&mut world);
    for (result, status) in [
        (TestResult::Fail, TestStatus::Failed),
        (TestResult::Timeout, TestStatus::Timeout),
        (TestResult::Error, TestStatus::Error),
    ] {
        add_run(&mut world, task, "a", "c1", TestResult::Pass);
        assert_eq!(statuses(&world, task)[0], TestStatus::Passed);
        let newest = add_run(&mut world, task, "a", "c1", result);
        assert_eq!(statuses(&world, task)[0], status);
        assert_eq!(world.derived(task).tests[0].event, Some(newest));
    }
    // The end of the run decides, not the order in which events arrive.
    let late = run(&world, task, "a", "c1", TestResult::Pass);
    world.add_at(task, 1, late.clone());
    assert_eq!(statuses(&world, task)[0], TestStatus::Error);
    world.add_at(task, 9000, late);
    assert_eq!(statuses(&world, task)[0], TestStatus::Passed);
}

#[test]
fn runs_only_count_for_their_commit() {
    let mut world = World::new();
    let task = in_review(&mut world);
    add_run(&mut world, task, "a", "c1", TestResult::Pass);
    world.link(task, LinkKind::Commit, "c2");
    assert_eq!(statuses(&world, task)[0], TestStatus::Missing);
    add_run(&mut world, task, "a", "c2", TestResult::Fail);
    // Back to the first commit, whose result is still there.
    world.link(task, LinkKind::Commit, "c1");
    assert_eq!(statuses(&world, task)[0], TestStatus::Passed);
}

#[test]
fn changed_definitions_and_contracts_invalidate_runs() {
    let mut world = World::new();
    let task = in_review(&mut world);
    world.edit(task).contracts_hash = Ok(Some(format!("sha256:{}", "1".repeat(64))));
    add_run(&mut world, task, "a", "c1", TestResult::Pass);
    assert_eq!(statuses(&world, task)[0], TestStatus::Passed);

    let original = world.snapshot.tasks[&task].clone();
    let changes: [fn(&mut TaskRecord); 5] = [
        |record| record.task.tests[0].cmd = "make all".into(),
        |record| record.task.tests[0].timeout = Some(60),
        |record| record.contracts_hash = Ok(Some(format!("sha256:{}", "2".repeat(64)))),
        |record| record.contracts_hash = Ok(None),
        |record| record.contracts_hash = Err("gone".into()),
    ];
    for change in changes {
        change(world.edit(task));
        assert_eq!(statuses(&world, task)[0], TestStatus::Outdated);
        *world.edit(task) = original.clone();
    }
}

#[test]
fn tests_without_a_commit_name_the_real_cause() {
    let mut world = World::new();
    let task = in_review(&mut world);
    world
        .edit(task)
        .events
        .retain(|event| !matches!(event.kind, EventKind::Link(_)));
    let error = world.plan(task, "done", None).unwrap_err();
    assert_eq!(
        failures(error),
        [(Guard::TestsPass, GuardFailureReason::NoCommit)]
    );
}

#[test]
fn all_failed_guards_are_reported() {
    let mut world = World::new();
    let story = world.story(None);
    let dependency = world.lone_task();
    let task = world.task(story, &[dependency]);
    let rules = &mut world
        .snapshot
        .workflows
        .get_mut("code")
        .unwrap()
        .transitions;
    rules[0].guards = vec![Guard::DepsDone, Guard::HasCommit];
    let error = world.plan(task, "in_progress", None).unwrap_err();
    let guards: Vec<Guard> = failures(error)
        .into_iter()
        .map(|(guard, _)| guard)
        .collect();
    assert_eq!(guards, [Guard::DepsDone, Guard::HasCommit]);
}

// --- event chains ---

/// The example from section 9.2.
#[test]
fn parallel_transitions_are_a_conflict_until_the_next_move() {
    let mut world = World::new();
    let task = world.lone_task();
    let a = world.raw(task, "open", "in_progress", &[]);
    let b = world.raw(task, "open", "cancelled", &[]);

    let derived = world.derived(task);
    assert!(derived.chain.is_conflict());
    assert_eq!(derived.chain.heads, [a, b]);
    assert_eq!(derived.state.as_deref(), Some("cancelled"));

    assert!(matches!(
        world.plan(task, "nowhere", Some("x")),
        Err(MoveError::UnknownState { .. })
    ));
    // The provisional head has no rule for "review", but the other one does.
    let error = world.plan(task, "review", None).unwrap_err();
    assert_eq!(
        failures(error),
        [(Guard::HasCommit, GuardFailureReason::NoCommit)]
    );
    world.link(task, LinkKind::Commit, "c1");
    let resolution = world.plan(task, "review", None).unwrap();
    assert_eq!(
        (resolution.from.as_str(), &resolution.prev),
        ("in_progress", &vec![a, b])
    );
    let head = world.go(task, "review").unwrap();

    let derived = world.derived(task);
    assert_eq!(derived.chain.heads, [head]);
    assert_eq!(derived.state.as_deref(), Some("review"));
}

#[test]
fn resolving_a_fork_without_any_rule_needs_force() {
    let mut world = World::new();
    let task = world.lone_task();
    let a = world.raw(task, "open", "in_progress", &[]);
    let b = world.raw(task, "open", "in_progress", &[]);
    assert_eq!(
        world.plan(task, "done", None),
        Err(MoveError::ResolutionNeedsForce {
            heads: vec!["in_progress".into(), "in_progress".into()],
            to: "done".into(),
            allowed: vec!["cancelled".into(), "in_progress".into(), "review".into()],
        })
    );
    let forced = world.plan(task, "done", Some("agreed")).unwrap();
    assert!(forced.forced);
    assert_eq!(forced.prev, [a, b]);
}

/// The provisional head decides first, even if its guards fail and those of
/// another head would not.
#[test]
fn the_provisional_head_takes_precedence() {
    let mut world = World::new();
    let task = world.lone_task();
    world.raw(task, "review", "done", &[]);
    world.raw(task, "review", "open", &[]);
    let missing = Id::generate();
    world.edit(task).task.depends_on = vec![missing];
    let error = world.plan(task, "in_progress", None).unwrap_err();
    assert_eq!(
        failures(error),
        [(
            Guard::DepsDone,
            GuardFailureReason::UnmetDependencies(vec![missing])
        )]
    );
}

/// Two people started the same task at the same time.
#[test]
fn a_head_can_be_confirmed_under_its_own_guards() {
    let mut world = World::new();
    let task = world.lone_task();
    let a = world.raw(task, "open", "in_progress", &[]);
    let b = world.raw(task, "open", "in_progress", &[]);
    let missing = Id::generate();
    world.edit(task).task.depends_on = vec![missing];
    let error = world.plan(task, "in_progress", None).unwrap_err();
    assert_eq!(
        failures(error),
        [(
            Guard::DepsDone,
            GuardFailureReason::UnmetDependencies(vec![missing])
        )]
    );
    world.edit(task).task.depends_on.clear();
    let confirmed = world.plan(task, "in_progress", None).unwrap();
    assert!(!confirmed.forced);
    assert_eq!(
        (confirmed.from.as_str(), confirmed.prev),
        ("open", vec![a, b])
    );
}

/// `from -> to` of the first resolution is a rule, so its result can be
/// confirmed in a second fork.
#[test]
fn a_resolution_can_be_confirmed() {
    let mut world = World::new();
    let task = world.lone_task();
    world.link(task, LinkKind::Commit, "c1");
    let a = world.raw(task, "open", "in_progress", &[]);
    let b = world.raw(task, "open", "cancelled", &[]);
    // The rule comes from the older head.
    let resolution = world.plan(task, "review", None).unwrap();
    assert_eq!(resolution.from, "in_progress");
    world.add(task, EventKind::Transition(resolution.clone()));
    world.add(task, EventKind::Transition(resolution));
    let confirmed = world.plan(task, "review", None).unwrap();
    assert_eq!(
        (confirmed.from.as_str(), confirmed.to.as_str()),
        ("in_progress", "review")
    );
    assert!(!confirmed.prev.contains(&a) && !confirmed.prev.contains(&b));
}

#[test]
fn a_forced_head_needs_force_to_be_confirmed() {
    let mut world = World::new();
    let task = world.lone_task();
    let mut forced = transition("in_progress", "review", &[]);
    if let EventKind::Transition(transition) = &mut forced {
        transition.forced = true;
        transition.reason = Some("x".into());
    }
    world.link(task, LinkKind::Commit, "c1");
    world.add(task, forced.clone());
    world.add(task, forced);
    assert!(matches!(
        world.plan(task, "review", None),
        Err(MoveError::ResolutionNeedsForce { .. })
    ));
    // `from` is then the state of the newest head.
    assert_eq!(
        world.plan(task, "review", Some("x")).unwrap().from,
        "review"
    );

    // The same state reached regularly in parallel is enough.
    world.raw(task, "in_progress", "review", &[]);
    assert!(world.plan(task, "review", None).is_ok());
}

/// The other head has a rule without guards for the target, which is used
/// although the target itself is a head that was reached with a guard.
#[test]
fn a_rule_from_a_head_takes_precedence_over_confirming() {
    let mut world = World::new();
    let task = world.lone_task();
    let missing = Id::generate();
    world.edit(task).task.depends_on = vec![missing];
    world.raw(task, "in_progress", "review", &[]);
    world.raw(task, "open", "in_progress", &[]);
    assert!(world.plan(task, "in_progress", None).is_ok());
}

/// A head that no rule leads to (forced, or the workflow changed).
#[test]
fn a_head_without_a_rule_needs_force_to_be_confirmed() {
    let mut world = World::new();
    let task = world.lone_task();
    world.raw(task, "open", "released", &[]);
    world.raw(task, "open", "cancelled", &[]);
    assert!(matches!(
        world.plan(task, "released", None),
        Err(MoveError::ResolutionNeedsForce { .. })
    ));
    assert!(world.plan(task, "released", Some("x")).is_ok());
}

#[test]
fn a_fork_can_always_be_cancelled() {
    let mut world = World::new();
    let task = world.lone_task();
    world.raw(task, "open", "cancelled", &[]);
    world.raw(task, "open", "cancelled", &[]);
    world.go(task, "cancelled").unwrap();
    assert!(!world.derived(task).chain.is_conflict());
}

#[test]
fn a_fork_in_the_middle_of_a_chain() {
    let mut world = World::new();
    let task = world.lone_task();
    let root = world.raw(task, "open", "in_progress", &[]);
    let a1 = world.raw(task, "in_progress", "review", &[root]);
    let a2 = world.raw(task, "review", "done", &[a1]);
    let b = world.raw(task, "in_progress", "cancelled", &[root]);
    assert_eq!(world.derived(task).chain.heads, [a2, b]);
    // Confirming the provisional state resolves the fork as well.
    world.go(task, "cancelled").unwrap();
    assert!(!world.derived(task).chain.is_conflict());
}

#[test]
fn causality_beats_clock_skew() {
    let mut world = World::new();
    let task = world.lone_task();
    let first = world.add_at(task, 5000, transition("open", "in_progress", &[]));
    let second = world.add_at(task, 10, transition("in_progress", "review", &[first]));
    let derived = world.derived(task);
    assert_eq!(derived.chain.heads, [second]);
    assert_eq!(derived.state.as_deref(), Some("review"));
}

#[test]
fn heads_with_the_same_time_are_ordered_by_id() {
    let mut world = World::new();
    let task = world.lone_task();
    let a = world.add_at(task, 10, transition("open", "in_progress", &[]));
    let b = world.add_at(task, 10, transition("open", "cancelled", &[]));
    assert!(a < b);
    let derived = world.derived(task);
    assert_eq!(derived.chain.heads, [a, b]);
    assert_eq!(derived.state.as_deref(), Some("cancelled"));
}

#[test]
fn missing_predecessors_are_reported() {
    let mut world = World::new();
    let task = world.lone_task();
    let missing = Id::generate();
    // A link exists, but it is not a transition.
    let link = world.link(task, LinkKind::Commit, "c1");
    let event = world.raw(task, "open", "in_progress", &[missing, link]);
    let derived = world.derived(task);
    let expected = [missing, link].map(|prev| MissingPrev { event, prev });
    assert_eq!(derived.chain.missing_prev, expected);
    assert_eq!(derived.state.as_deref(), Some("in_progress"));
}

#[test]
fn the_next_move_leads_out_of_a_cycle_without_head() {
    let mut world = World::new();
    let task = world.lone_task();
    let a = world.raw(task, "open", "in_progress", &[]);
    let b = world.raw(task, "in_progress", "review", &[a]);
    let EventKind::Transition(first) = &mut world.edit(task).events[0].kind else {
        panic!("expected a transition");
    };
    first.prev = vec![b];

    let derived = world.derived(task);
    assert_eq!(derived.chain.cycles, [vec![a, b]]);
    assert!(derived.chain.heads.is_empty());
    assert_eq!(derived.state.as_deref(), Some("review"));

    let head = world.go(task, "in_progress").unwrap();
    let derived = world.derived(task);
    assert_eq!(derived.chain.heads, [head]);
    assert_eq!(derived.state.as_deref(), Some("in_progress"));
}

// --- dependencies, stories, milestones ---

#[test]
fn dependency_cycles() {
    let mut world = World::new();
    let story = world.story(None);
    let a = world.task(story, &[]);
    let b = world.task(story, &[a]);
    let c = world.task(story, &[b]);
    assert!(world.project().dependency_cycles.is_empty());
    world.edit(a).task.depends_on = vec![b];
    assert_eq!(world.project().dependency_cycles, [vec![a, b]]);
    world.edit(c).task.depends_on = vec![c];
    assert_eq!(world.project().dependency_cycles, [vec![a, b], vec![c]]);
}

#[test]
fn story_status() {
    let mut world = World::new();
    let story = world.story(None);
    let status = |world: &World| world.project().stories[&story];
    assert_eq!(status(&world), Category::Todo);

    let (a, b) = (world.task(story, &[]), world.task(story, &[]));
    // Tasks of other stories have no influence.
    let other = world.lone_task();
    world.finish(other);
    assert_eq!(status(&world), Category::Todo);

    world.finish(a);
    assert_eq!(status(&world), Category::Active);
    world.go(b, "cancelled").unwrap();
    assert_eq!(status(&world), Category::Done);
    // The cancelled task does not count next to an open one.
    let c = world.task(story, &[]);
    world.go(a, "cancelled").unwrap();
    assert_eq!(status(&world), Category::Todo);
    world.go(c, "cancelled").unwrap();
    assert_eq!(status(&world), Category::Cancelled);
}

#[test]
fn a_story_is_not_done_while_a_task_is_unreadable() {
    let mut world = World::new();
    let story = world.story(None);
    let (a, b) = (world.task(story, &[]), world.task(story, &[]));
    world.finish(a);
    world.finish(b);
    assert_eq!(world.project().stories[&story], Category::Done);
    world.edit(b).unreadable_events.push("broken.json".into());
    assert_eq!(world.project().stories[&story], Category::Active);
}

#[test]
fn milestone_status() {
    let mut world = World::new();
    let milestone = world.milestone();
    let status = |world: &World| world.project().milestones[&milestone];
    assert_eq!(status(&world), Category::Todo);

    let (first, second) = (world.story(Some(milestone)), world.story(Some(milestone)));
    let (a, b) = (world.task(first, &[]), world.task(second, &[]));
    assert_eq!(status(&world), Category::Todo);
    world.finish(a);
    assert_eq!(status(&world), Category::Active);
    world.go(b, "cancelled").unwrap();
    assert_eq!(status(&world), Category::Done);
    world.go(a, "cancelled").unwrap();
    assert_eq!(status(&world), Category::Cancelled);
}

// --- together with real files ---

/// Two clones write in parallel, git merges the files, the next move decides.
#[test]
fn conflict_and_resolution_on_disk() {
    let world = World::new();
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &str, text: String| std::fs::write(dir.path().join(path), text).unwrap();
    write(
        "milepost.json",
        json!({"schema": 1, "name": "test"}).to_string(),
    );
    std::fs::create_dir(dir.path().join("workflows")).unwrap();
    let workflow = &world.snapshot.workflows["code"];
    write(
        "workflows/code.json",
        serde_json::to_string(workflow).unwrap(),
    );

    let repo = PmRepo::open(dir.path()).unwrap();
    let mut source = World::new();
    let task = source.lone_task();
    repo.write_task(&source.snapshot.tasks[&task].task).unwrap();

    let plan = |to| {
        let snapshot = repo.load();
        assert!(snapshot.problems.is_empty(), "{:?}", snapshot.problems);
        let request = MoveRequest {
            task,
            to,
            force: None,
        };
        let transition =
            plan_move(&snapshot, &Projection::new(&snapshot), &Linear, request).unwrap();
        Event::new("test", EventKind::Transition(transition))
    };
    // Both are planned before either of them is stored.
    let parallel = [plan("in_progress"), plan("cancelled")];
    for event in &parallel {
        repo.append_event(task, event).unwrap();
    }
    let derived = |repo: &PmRepo| Projection::new(&repo.load()).tasks.remove(&task).unwrap();
    assert!(derived(&repo).chain.is_conflict());

    repo.append_event(task, &plan("cancelled")).unwrap();
    let resolved = derived(&repo);
    assert!(!resolved.chain.is_conflict());
    assert_eq!(resolved.state.as_deref(), Some("cancelled"));
}
