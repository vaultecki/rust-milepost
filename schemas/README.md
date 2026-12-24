# JSON schemas

Public description of all files in a PM repository (JSON Schema 2020-12). The
directory name is the value of the `schema` field in the files.

| Schema | File |
|---|---|
| `milepost` | `milepost.json` |
| `repos` | `repos.json` |
| `local` | `.milepost/local.json` |
| `milestone` | `milestones/<uuid>/milestone.json` |
| `story` | `stories/<uuid>/story.json` |
| `task` | `tasks/<uuid>/task.json` |
| `event` | `tasks/<uuid>/events/<event-uuid>.json` |
| `workflow` | `workflows/<type>.json` |

Unknown fields are allowed and ignored. Some rules cannot be expressed in the
schemas, but files that break them are rejected as well:

- `id` equals the name of the directory or event file, and the `type` of a
  workflow equals its file name.
- Test ids are unique within a task.
- Contract paths lie below `contracts/` and contain no `..`, `.` or empty
  components.
- `initial`, `from` and `to` of a workflow refer to defined states (`from` may
  be `*`), and no pair of `from` and `to` occurs twice.
