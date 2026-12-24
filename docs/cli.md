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

## Data

| Command | `data` |
|---|---|
| `init` | `path`, `name` |
| `repo add` | `alias`, `url` |
| `repo path` | `alias`, `path` (absolute) |
| `milestone new` | `milestone` |
| `story new` | `story` |
| `task new` | `task` |
| `task move` | `task` (after the move), `event` |
| `task link` | `task` (with the new link), `event` |
| `task comment` | `event` |
| `list tasks`, `list` | `tasks` |
| `list stories` | `stories` |
| `list milestones` | `milestones` |
| `show <task>` | `task`, `chain`, `events` |
| `show <story>` | `story`, `tasks` |
| `show <milestone>` | `milestone`, `stories` |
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
- **Story, milestone**
  - `status`: `todo`, `active`, `done`, `cancelled`

`chain` describes the transitions of a task: `heads` (ids), `missing_prev`
(objects with `event` and `prev`) and `cycles` (lists of ids).

## Exit codes and error codes

| Exit | Meaning | Codes |
|---|---|---|
| 0 | Success | |
| 1 | General error | `IO_ERROR`, `SCHEMA_ERROR`, `ALREADY_INITIALIZED`, `ALREADY_EXISTS`, `WORKFLOW_UNAVAILABLE` |
| 2 | Wrong usage | `USAGE`, `INVALID_ARGUMENT`, `ACTOR_UNKNOWN` |
| 3 | Not found or ambiguous | `PM_NOT_FOUND`, `NOT_FOUND`, `AMBIGUOUS_ID` |
| 4 | Move not allowed | `INVALID_TRANSITION`, `GUARD_FAILED` |
| 6 | Problem with git or a code repository | `REPO_UNAVAILABLE`, `COMMIT_NOT_FOUND` |
| 5, 7 | Reserved for `verify` and tests | |

Until version 1.0 new codes may be added, but existing ones do not change.

Notable `details`:

| Code | Fields |
|---|---|
| `SCHEMA_ERROR`, `INVALID_ARGUMENT` | where applicable `path` (or `paths`) and `violations`, a list of `field` (JSON pointer) and `message` |
| `AMBIGUOUS_ID` | `id`, `matches` |
| `INVALID_TRANSITION` | `to`, `allowed`, and `from`, or `heads` when resolving parallel transitions |
| `REPO_UNAVAILABLE` | `repo` (alias), and `path` if one is set but unusable |
| `COMMIT_NOT_FOUND` | `repo` (alias), `value` (the hash, branch or tag that was not found) |
| `GUARD_FAILED` | `from`, `to`, `failures`: a list of `guard`, `message` and for `deps_done` also `dependencies` |
