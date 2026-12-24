# Milepost

A local, git-based tracker for projects and tasks. Tasks follow a configurable
state machine with test gates and refer to commits in any number of code
repositories. There is no server: everything is a JSON file in a git repository,
and git does the synchronization. People and AI agents use the same command line,
and every command supports `--json`.

Milepost is in early development. The specification is [DESIGN.md](DESIGN.md)
(in German).

## Installation

Milepost needs Rust 1.89 or later and git. It is tested with git 2.56 and with the
git version of the CI runners, which the CI log shows. Git 2.17 and later should
work, but that is untested.

```sh
cargo install --path .
```

It works on Linux and macOS. On Windows it compiles but is untested, and running
tests is not supported.

## First steps

```sh
mkdir my-project-pm && cd my-project-pm && git init
milepost init
milepost repo add core git@example.com:team/core.git
milepost repo path core ~/src/core      # local, not committed

milepost story new "Feature A"          # prints the id
milepost task new "Build feature A" --story <id> --repo core --test unit:120="make test"
milepost task move <id> in_progress
milepost task link <id> --commit HEAD   # the commit in ~/src/core
milepost task move <id> review
milepost task move <id> done            # runs the test first

milepost verify
git add -A && git commit -m "Feature A is done"
```

Events record who caused them: `--as <name>`, else `actor` in
`.milepost/local.json`, else git's `user.name`. Agents should use a name of their
own, such as `--as agent:claude`.

Ids can be shortened to a unique prefix. To work from another directory, use
`--pm <path>` or set `MILEPOST_PM`. Titles, descriptions and tests are changed
directly in `task.json`.

All commands, JSON fields, error codes and exit codes are described in
[docs/cli.md](docs/cli.md), the file formats in [schemas/](schemas/README.md).

## Security

- **Test commands are executable code.** Milepost trusts the `cmd` fields of a PM
  repository. Check them before you use somebody else's.
- Tests never run on their own after cloning or pulling, only through
  `task test`, `task move` and `verify --rerun`.
- **A worktree is not a sandbox.** Tests can access everything you can, and they
  inherit your environment variables, including any secrets.
- Gates are guard rails, not access control. Whoever can write to the PM
  repository can do anything. `verify` reveals what has bypassed the gates.

## Good to know

**Tests**
- Each test runs in a fresh worktree with nothing but the commit, so the command
  has to install its dependencies itself. Set a longer timeout if needed.
- Processes that a test leaves in the background are killed when it ends.
- Output is kept in `.milepost/logs/<event-id>.log` on your machine, limited to
  the last 1 MiB. Logs can be deleted at any time; results stay valid.

**Code repositories**
- Milepost never fetches. If a commit is unknown, run `git fetch` yourself.
- In a **shallow clone** git may not know that a release contains a commit. The
  guard `has_release` then stays closed; `git fetch --unshallow` helps.
- With forks or several remotes, it is enough if one remote of the local path has
  the URL from `repos.json`; otherwise `verify` warns. Remote branches are named
  with their remote, as in `--branch upstream/main`.
- Repositories with SHA-256 hashes work like any other. They need git 2.29.

**Workflows** in `workflows/` can be changed at any time, but they are not
versioned. Old transitions are judged by today's workflow, so `verify` may warn
about transitions that were fine back then.

**Parallel work:** if two people move the same task at the same time, both
transitions survive the git merge. `verify` reports the conflict, and the next
`task move` resolves it.

## Versions

Milepost follows [semantic versioning](https://semver.org). Until 1.0, error codes
and exit codes may be added, but existing ones do not change. The files have their
own version in the field `schema`: unknown fields are ignored, while files with a
newer version are refused. `milepost version --json` shows what is supported.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo deny check licenses
```

## License

[Apache-2.0](LICENSE)
