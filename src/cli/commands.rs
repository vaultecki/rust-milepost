use std::io;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::view::{self, line};
use super::{
    Cli, Command, LinkTarget, ListKind, MilestoneCommand, NewTask, RepoCommand, StoryCommand,
    TaskCommand,
};
use crate::code_repos::{CodeRepos, git_error};
use crate::git::{self, CodeRepo};
use crate::model::{
    Comment, Event, EventKind, Id, Link, LinkKind, Milestone, SCHEMA_VERSION, Story, Task, TestDef,
};
use crate::output::{CliError, ErrorCode, Output, warn};
use crate::projection::Projection;
use crate::store::{
    ContractError, PM_ENV_VAR, PmRepo, Snapshot, find_pm_root, resolve_contract, resolve_prefix,
};
use crate::workflow::{Force, MoveError, MoveRequest, plan_move};

pub(super) fn run(cli: Cli) -> Result<Output, CliError> {
    let Cli {
        command, pm, actor, ..
    } = cli;
    let open = || Context::open(pm.as_deref(), actor);
    match command {
        Command::Version => Ok(version()),
        Command::Init => init(&current_dir()?.join(pm.unwrap_or_default())),
        Command::Repo(RepoCommand::Add { alias, url }) => open()?.repo_add(&alias, &url),
        Command::Repo(RepoCommand::Path { alias, path }) => open()?.repo_path(&alias, &path),
        Command::Milestone(MilestoneCommand::New { title }) => open()?.milestone_new(title),
        Command::Story(StoryCommand::New { title, milestone }) => {
            open()?.story_new(title, milestone.as_deref())
        }
        Command::Task(TaskCommand::New(args)) => open()?.task_new(args),
        Command::Task(TaskCommand::Move {
            id, state, reason, ..
        }) => open()?.task_move(&id, &state, reason.as_deref()),
        Command::Task(TaskCommand::Link { id, target }) => open()?.task_link(&id, target),
        Command::Task(TaskCommand::Comment { id, text }) => open()?.task_comment(&id, text),
        Command::List { what } => Ok(open()?.list(what)),
        Command::Show { id } => open()?.show(&id),
    }
}

fn current_dir() -> Result<PathBuf, CliError> {
    std::env::current_dir().map_err(|error| {
        let message = format!("cannot determine the current directory: {error}");
        CliError::new(ErrorCode::IoError, message, json!({}))
    })
}

fn version() -> Output {
    let version = env!("CARGO_PKG_VERSION");
    Output {
        data: json!({ "version": version, "schema_versions": [SCHEMA_VERSION] }),
        text: format!("milepost {version} (file formats: schema {SCHEMA_VERSION})\n"),
    }
}

fn init(root: &Path) -> Result<Output, CliError> {
    std::fs::create_dir_all(root).map_err(|error| io_error(root, &error))?;
    let root = root
        .canonicalize()
        .map_err(|error| io_error(root, &error))?;
    let name = root
        .file_name()
        .map_or_else(|| "milepost".into(), |name| name.to_string_lossy());
    let repo = PmRepo::init(&root, &name)?;
    if !git::is_work_tree(&root) {
        warn("this directory is not in a git repository yet; run: git init");
    }
    let path = root.display();
    Ok(Output {
        data: json!({ "path": root.to_string_lossy(), "name": repo.name() }),
        text: format!("Created PM repository '{}' in {path}\n", line(repo.name())),
    })
}

fn io_error(path: &Path, error: &io::Error) -> CliError {
    CliError::new(
        ErrorCode::IoError,
        format!("{}: {error}", path.display()),
        json!({ "path": path.to_string_lossy() }),
    )
}

struct Context {
    repo: PmRepo,
    actor: Option<String>,
    cwd: PathBuf,
}

impl Context {
    fn open(pm: Option<&Path>, actor: Option<String>) -> Result<Self, CliError> {
        let cwd = current_dir()?;
        let env = std::env::var_os(PM_ENV_VAR);
        let root = find_pm_root(pm, env.as_deref(), &cwd)?;
        let repo = PmRepo::open(root)?;
        Ok(Self { repo, actor, cwd })
    }

    /// Broken files do not stop a command, but they are never hidden.
    fn load(&self) -> Snapshot {
        let snapshot = self.repo.load();
        for problem in &snapshot.problems {
            warn(problem);
        }
        snapshot
    }

    /// `--as`, then the local settings, then git (section 8.2).
    fn actor(&self) -> Result<String, CliError> {
        if let Some(actor) = &self.actor {
            return Ok(actor.clone());
        }
        if let Some(actor) = self.repo.local_config()?.actor {
            return Ok(actor);
        }
        git::user_name(self.repo.root()).ok_or_else(|| {
            let message = "unknown actor: use --as, set \"actor\" in .milepost/local.json, \
                           or set git config user.name";
            CliError::new(ErrorCode::ActorUnknown, message, json!({}))
        })
    }

    fn repo_add(&self, alias: &str, url: &str) -> Result<Output, CliError> {
        if !self.repo.add_repo(alias, url)? {
            return Err(CliError::new(
                ErrorCode::AlreadyExists,
                format!("repository '{alias}' is already registered"),
                json!({ "alias": alias }),
            ));
        }
        Ok(Output {
            data: json!({ "alias": alias, "url": url }),
            text: format!("Registered repository '{}'\n", line(alias)),
        })
    }

    fn repo_path(&self, alias: &str, path: &Path) -> Result<Output, CliError> {
        self.require_repo(alias)?;
        // Relative paths in the file are relative to the PM root, but the one
        // on the command line is relative to the current directory.
        let given = self.cwd.join(path);
        let path = given
            .canonicalize()
            .map_err(|error| io_error(&given, &error))?;
        let text = path.to_str().filter(|_| path.is_dir()).ok_or_else(|| {
            CliError::new(
                ErrorCode::InvalidArgument,
                format!("{} is not a directory with a UTF-8 path", path.display()),
                json!({ "path": path.to_string_lossy() }),
            )
        })?;
        CodeRepo::open(&path).map_err(|error| git_error(alias, error))?;
        self.repo.set_local_path(alias, text)?;
        Ok(Output {
            data: json!({ "alias": alias, "path": text }),
            text: format!("Repository '{}' is at {text}\n", line(alias)),
        })
    }

    fn require_repo(&self, alias: &str) -> Result<(), CliError> {
        if self.repo.repos()?.repos.contains_key(alias) {
            return Ok(());
        }
        Err(CliError::new(
            ErrorCode::NotFound,
            format!("repository '{alias}' is not registered; use: milepost repo add"),
            json!({ "alias": alias }),
        ))
    }

    fn milestone_new(&self, title: String) -> Result<Output, CliError> {
        let milestone = Milestone {
            schema: SCHEMA_VERSION,
            id: Id::generate(),
            title,
            description: String::new(),
        };
        self.repo.write_milestone(&milestone)?;
        let snapshot = self.load();
        self.created("milestone", milestone.id, &snapshot)
    }

    fn story_new(&self, title: String, milestone: Option<&str>) -> Result<Output, CliError> {
        let snapshot = self.load();
        let milestone = milestone
            .map(|prefix| resolve(prefix, "milestone", snapshot.milestones.keys()))
            .transpose()?;
        let story = Story {
            schema: SCHEMA_VERSION,
            id: Id::generate(),
            milestone,
            title,
            description: String::new(),
        };
        self.repo.write_story(&story)?;
        self.created("story", story.id, &self.repo.load())
    }

    fn task_new(&self, args: NewTask) -> Result<Output, CliError> {
        let snapshot = self.load();
        let story = resolve(&args.story, "story", snapshot.stories.keys())?;
        let depends_on = args
            .depends_on
            .iter()
            .map(|prefix| resolve(prefix, "task", snapshot.tasks.keys()))
            .collect::<Result<_, _>>()?;
        self.require_repo(&args.repo)?;
        if !snapshot.workflows.contains_key(&args.kind) {
            return Err(MoveError::WorkflowUnavailable(args.kind).into());
        }
        for contract in &args.contracts {
            match resolve_contract(self.repo.root(), contract) {
                Ok(_) => {}
                // Writing the contract may be the very purpose of the task.
                Err(ContractError::Io { source, .. })
                    if source.kind() == io::ErrorKind::NotFound =>
                {
                    warn(format_args!("contract '{contract}' does not exist yet"));
                }
                Err(error) => return Err(error.into()),
            }
        }
        let task = Task {
            schema: SCHEMA_VERSION,
            id: Id::generate(),
            kind: args.kind,
            story,
            title: args.title,
            description: String::new(),
            repo: args.repo,
            depends_on,
            contracts: args.contracts,
            tests: args
                .tests
                .into_iter()
                .map(|(id, cmd)| TestDef {
                    id,
                    cmd,
                    timeout: None,
                })
                .collect(),
        };
        self.repo.write_task(&task)?;
        self.created("task", task.id, &self.repo.load())
    }

    fn created(&self, kind: &str, id: Id, snapshot: &Snapshot) -> Result<Output, CliError> {
        let entity = view::entity(snapshot, &Projection::new(snapshot), id)
            .ok_or_else(|| not_found(kind, &id.to_string()))?;
        Ok(Output {
            data: json!({ kind: entity }),
            text: format!("Created {kind} {id}\n"),
        })
    }

    fn task_move(&self, id: &str, to: &str, reason: Option<&str>) -> Result<Output, CliError> {
        let snapshot = self.load();
        let task = resolve(id, "task", snapshot.tasks.keys())?;
        let request = MoveRequest {
            task,
            to,
            force: reason.map(|reason| Force { reason }),
        };
        let projection = Projection::new(&snapshot);
        let transition = plan_move(&snapshot, &projection, &CodeRepos::new(&self.repo), request)?;
        let text = format!(
            "Moved task {task} from {} to {}\n",
            line(&transition.from),
            line(&transition.to)
        );
        let event = Event::new(self.actor()?, EventKind::Transition(transition));
        self.repo.append_event(task, &event)?;

        Ok(self.changed(task, &event, text))
    }

    /// Stores the commit that the reference points to now, because branches and
    /// tags can move later (section 8.4).
    fn task_link(&self, id: &str, target: LinkTarget) -> Result<Output, CliError> {
        let snapshot = self.load();
        let task = resolve(id, "task", snapshot.tasks.keys())?;
        let (Some(record), Some((kind, value))) = (snapshot.tasks.get(&task), target.into_parts())
        else {
            return Err(not_found("task", id));
        };
        let alias = &record.task.repo;
        let code = CodeRepos::new(&self.repo).open(alias)?;
        let commit = code
            .resolve(kind, &value)
            .map_err(|error| git_error(alias, error))?;
        if kind == LinkKind::Commit && value == "HEAD" && code.is_dirty() {
            warn(format_args!(
                "repository '{alias}' has uncommitted changes, which are not part of {commit}"
            ));
        }
        let value = match kind {
            LinkKind::Commit => commit.clone(),
            LinkKind::Branch | LinkKind::Release => value,
        };
        let text = format!("Linked task {task} to commit {commit}\n");
        let link = Link {
            kind,
            value,
            commit,
        };
        let event = Event::new(self.actor()?, EventKind::Link(link));
        self.repo.append_event(task, &event)?;
        Ok(self.changed(task, &event, text))
    }

    /// The task after `event` has been stored.
    fn changed(&self, task: Id, event: &Event, text: String) -> Output {
        let snapshot = self.repo.load();
        let entity = view::entity(&snapshot, &Projection::new(&snapshot), task);
        Output {
            data: json!({ "task": entity, "event": event }),
            text,
        }
    }

    fn task_comment(&self, id: &str, text: String) -> Result<Output, CliError> {
        let snapshot = self.load();
        let task = resolve(id, "task", snapshot.tasks.keys())?;
        let event = Event::new(self.actor()?, EventKind::Comment(Comment { text }));
        self.repo.append_event(task, &event)?;
        Ok(Output {
            data: json!({ "event": event }),
            text: format!("Commented on task {task}\n"),
        })
    }

    fn list(&self, what: ListKind) -> Output {
        let snapshot = self.load();
        let projection = Projection::new(&snapshot);
        let (key, ids): (_, Vec<Id>) = match what {
            ListKind::Tasks => ("tasks", snapshot.tasks.keys().copied().collect()),
            ListKind::Stories => ("stories", snapshot.stories.keys().copied().collect()),
            ListKind::Milestones => ("milestones", snapshot.milestones.keys().copied().collect()),
        };
        Output {
            data: json!({ key: view::entities(&snapshot, &projection, &ids) }),
            text: view::rows(&snapshot, &projection, &ids),
        }
    }

    fn show(&self, id: &str) -> Result<Output, CliError> {
        let snapshot = self.load();
        let ids = snapshot
            .tasks
            .keys()
            .chain(snapshot.stories.keys())
            .chain(snapshot.milestones.keys());
        let id = resolve(id, "task, story or milestone", ids)?;
        view::show(&snapshot, &Projection::new(&snapshot), id)
            .ok_or_else(|| not_found("entry", &id.to_string()))
    }
}

/// `kind` tells which ids were searched.
fn resolve<'a>(
    prefix: &str,
    kind: &str,
    ids: impl Iterator<Item = &'a Id>,
) -> Result<Id, CliError> {
    resolve_prefix(prefix, ids.copied()).map_err(|error| {
        let mut error = CliError::from(error);
        error.message = format!("{kind}: {}", error.message);
        error
    })
}

fn not_found(kind: &str, id: &str) -> CliError {
    let message = format!("{kind} {id} does not exist");
    CliError::new(ErrorCode::NotFound, message, json!({ "id": id }))
}
