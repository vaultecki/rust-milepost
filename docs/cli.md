# Command line contract

For scripts and agents. JSON fields, error codes and exit codes listed here are
stable; the text output for people is not.

## Conventions

- `--json` works with every command and prints exactly one JSON document on
  stdout, also for errors and wrong usage. Warnings go to stderr as
  `warning: ...`.
- There are never prompts or colors.
- Success: `{"ok": true, "data": {...}}`
- Error: `{"ok": false, "error": {"code": "...", "message": "...", "details": {...}}}`.
  `details` is always an object. Rely on `code` and `details`, not on `message`.
- Ids can be shortened to a unique prefix.
- Broken files are reported as warnings and do not stop unrelated commands.
- Put `--` before text that starts with a hyphen:
  `milepost task comment <id> -- "- item"`.

The PM repository is taken from `--pm`, then `MILEPOST_PM`, then the current
directory and its parents. `init` uses only `--pm` or the current directory.

The actor in events is taken from `--as`, then `actor` in
`.milepost/local.json`, then `git config user.name`.

## Code repositories

`task link` and the guard `has_release` need a local checkout, set with
`milepost repo path <alias> <path>`. Nothing is ever fetched automatically.

- `--commit` takes a hash, possibly abbreviated, or exactly `HEAD`, but no other
  revision. The full hash is stored. With `HEAD` there is a warning if the
  checkout has uncommitted changes.
- `--branch` takes a local branch, or a remote-tracking branch including its
  remote, such as `origin/main`.
- `--release` takes a tag.

The event keeps the commit the branch or tag points to at that moment. If the
branch moves on, link it again.

## Tests

Running tests works on Linux and macOS. Elsewhere it fails with `UNSUPPORTED`.

Tests are defined in `task.json`, or with
`task new --test <id>[:<seconds>]=<cmd>`. Without a timeout, `default_timeout`
from `.milepost/local.json` applies (60 seconds).

- `task test` runs all tests of a task, or a single one, on its current commit.
- `task move` runs missing and outdated tests by itself if they are all that
  blocks the move. It does not repeat tests that have failed; use `task test`.
- Each test runs with `sh -c` in a fresh worktree that contains nothing but the
  commit. It has to install its own dependencies.
- The contracts of the task are below `$MILEPOST_CONTRACTS_DIR`, for example
  `$MILEPOST_CONTRACTS_DIR/contracts/feature-a/user.schema.json`.
- If no commit or branch is linked to the task, the command fails and records
  nothing. If a commit is linked but missing in the local repository, a
  `test_run` with the result `error` is recorded; push or fetch the commit.
- When a test ends, processes it has left in the background are ended too.
- The output is kept in `.milepost/logs/<event-id>.log` (the last 1 MiB). It is
  not needed for the result to be valid.

**Security:** test commands are executable code. Check the `cmd` fields before
running tests from somebody else's PM repository. A worktree is not a sandbox,
and tests inherit all environment variables, including secrets. Only `task test`
and `task move` ever run tests.

## Verify

`verify` checks the whole PM repository. It never changes anything: neither
files nor events, not even with `--rerun`. The exit code is 5 if there are
errors; warnings alone do not count.

- `--repos` also checks that linked commits and tags exist in the code
  repositories, and that releases contained the commit they were used for.
- `--rerun` runs all tests again that count as passed today, except those of
  cancelled tasks. Their output is not kept.

The report has the lists `errors`, `warnings` and `forced`. An entry of the first
two has `code`, `message`, `task` (or `null`) and `events` (ids, may be empty).
`forced` lists all forced transitions with `task`, `event`, `at`, `by`, `from`,
`to` and `reason`.

| Error | Meaning |
|---|---|
| `FILE_INVALID` | Unreadable, damaged, newer or misplaced file |
| `WORKFLOW_STRUCTURE` | Unreachable state, dead end, or no successful final state |
| `WORKFLOW_MISSING` | The type of a task has no valid workflow |
| `STATE_UNDEFINED` | The workflow does not define the state of a task |
| `REFERENCE_MISSING` | Story, milestone, dependency or repository does not exist |
| `CONTRACT_INVALID` | A contract breaks the path rules or is a symlink |
| `DEPENDENCY_CYCLE` | Tasks depend on each other |
| `PREV_MISSING`, `PREV_CYCLE`, `FROM_MISMATCH` | The chain of transitions is damaged |
| `CONFLICT` | Parallel transitions; the next `task move` resolves them |
| `GUARD_NOT_MET` | A guard was not fulfilled at the time of the transition |
| `EVIDENCE_INVALID` | A transition refers to test runs that do not support it |
| `COMMIT_MISSING` | The current commit, or the commit or tag of a release, does not exist (`--repos`) |
| `RERUN_FAILED` | A test that had passed does not pass any more (`--rerun`); the message has the exit code |

| Warning | Meaning |
|---|---|
| `CLOCK_SKEW` | The event that fulfills a guard exists, but by its time only after the transition |
| `COMMIT_MISSING` | The commit of a superseded link does not exist, for example after a rebase (`--repos`) |
| `CONTRACT_MISSING` | A contract has not been written yet |
| `DEPENDENCY_REOPENED` | A task is active although a dependency is not completed |
| `DEPENDENCY_NOT_DONE` | According to the clocks, a dependency was not completed in time |
| `NOT_ALLOWED_TODAY` | Today's workflow does not have this transition |
| `NOT_FULLY_VERIFIABLE` | Tests or contracts have changed since, or a shallow clone lacks history |
| `UNCOMMITTED_CHANGES`, `PM_NOT_IN_GIT` | State of the PM repository |
| `REPO_UNAVAILABLE` | A code repository cannot be opened |
| `REMOTE_MISMATCH` | No remote of the local path has the URL from `repos.json` |

## Data

| Command | `data` |
|---|---|
| `init` | `path`, `name` |
| `repo add` | `alias`, `url` |
| `repo path` | `alias`, `path` (absolute) |
| `milestone new` | `milestone` |
| `story new` | `story` |
| `task new` | `task` |
| `task move` | `task` (after the move), `event`, `runs` (tests it has run) |
| `task test` | `task`, `runs` |
| `task link` | `task` (with the new link), `event` |
| `task comment` | `event` |
| `list tasks`, `list` | `tasks` |
| `list stories` | `stories` |
| `list milestones` | `milestones` |
| `show <task>` | `task`, `chain`, `events` |
| `show <story>` | `story`, `tasks` |
| `show <milestone>` | `milestone`, `stories` |
| `verify` | `errors` (empty), `warnings`, `forced` |
| `version` | `version`, `schema_versions` |
| `--help` | `help` |

Tasks, stories, milestones and events have the fields of their files, see
[`schemas/`](../schemas/README.md), plus these derived ones:

- **Task**
  - `state`: `null` if unknown (unreadable event, or missing workflow)
  - `category`: `todo`, `active`, `done`, `cancelled`, or `null` if unknown
  - `conflict`: true if parallel transitions have to be resolved. `state` is
    provisional then.
  - `current_commit`: string or `null`
  - `unmet_dependencies`: ids from `depends_on` that are not completed
  - `test_status`: for each test an object with `test`, `status` and `event`
    (the run that decides, or `null`). `status` is the
    `result` of that run (`pass`, `fail`, `timeout`, `error`), or `missing` (no
    run for the current commit), or `outdated` (test or contract changed since).
- **Story, milestone**
  - `status`: `todo`, `active`, `done`, `cancelled`

Each entry of `runs` has the `event` and `log`, the path of the output or
`null`.

`chain` describes the transitions of a task: `heads` (ids), `missing_prev`
(objects with `event` and `prev`) and `cycles` (lists of ids).

## Exit codes and error codes

| Exit | Meaning | Codes |
|---|---|---|
| 0 | Success | |
| 1 | General error | `IO_ERROR`, `SCHEMA_ERROR`, `ALREADY_INITIALIZED`, `ALREADY_EXISTS`, `WORKFLOW_UNAVAILABLE`, `CONTRACT_UNAVAILABLE`, `INTERRUPTED`, `UNSUPPORTED` |
| 2 | Wrong usage | `USAGE`, `INVALID_ARGUMENT`, `ACTOR_UNKNOWN` |
| 3 | Not found or ambiguous | `PM_NOT_FOUND`, `NOT_FOUND`, `AMBIGUOUS_ID` |
| 4 | Move not allowed | `INVALID_TRANSITION`, `GUARD_FAILED` |
| 5 | `verify` has found errors | `VERIFY_FAILED` |
| 6 | Problem with git or a code repository | `REPO_UNAVAILABLE`, `COMMIT_NOT_FOUND` |
| 7 | A test has not passed | `TEST_FAILED` |

Until version 1.0 new codes may be added, but existing ones do not change.

Notable `details`:

| Code | Fields |
|---|---|
| `SCHEMA_ERROR`, `INVALID_ARGUMENT` | where applicable `path` (or `paths`) and `violations`, a list of `field` (JSON pointer) and `message` |
| `AMBIGUOUS_ID` | `id`, `matches` |
| `INVALID_TRANSITION` | `to`, `allowed`, and `from`, or `heads` when resolving parallel transitions |
| `REPO_UNAVAILABLE` | `repo` (alias), and `path` if one is set but unusable |
| `COMMIT_NOT_FOUND` | `repo` (alias), `value` (the hash, branch or tag that was not found) |
| `GUARD_FAILED` | `from`, `to`, `failures`: a list of `guard`, `message` for `deps_done` also `dependencies`, and for `tests_pass` also `tests` (as in `test_status`). `runs`, if tests were run |
| `TEST_FAILED` | `id`, `runs` |
| `VERIFY_FAILED` | the report: `errors`, `warnings`, `forced` |
