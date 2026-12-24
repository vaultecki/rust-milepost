//! Command line interface (section 12), a thin layer over the library.

mod commands;
mod view;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::builder::NonEmptyStringValueParser;
use clap::error::ErrorKind;
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::json;

use crate::model::{LinkKind, TestDef};
use crate::output::{CliError, ErrorCode, Output, finish};

#[derive(Debug, Parser)]
#[command(
    name = "milepost",
    about = "Local, git-based project and task tracker",
    color = clap::ColorChoice::Never
)]
struct Cli {
    /// Print one JSON document on stdout
    #[arg(long, global = true)]
    json: bool,
    /// Root of the PM repository
    #[arg(long, global = true, value_name = "PATH")]
    pm: Option<PathBuf>,
    /// Name recorded in events, for example agent:claude
    #[arg(long = "as", global = true, value_name = "ACTOR", value_parser = NonEmptyStringValueParser::new())]
    actor: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Create a PM repository in the current directory, or in --pm
    Init,
    /// Manage code repositories
    #[command(subcommand)]
    Repo(RepoCommand),
    /// Manage milestones
    #[command(subcommand)]
    Milestone(MilestoneCommand),
    /// Manage stories
    #[command(subcommand)]
    Story(StoryCommand),
    /// Manage tasks
    #[command(subcommand)]
    Task(TaskCommand),
    /// List tasks, stories or milestones
    List {
        #[arg(value_enum, default_value_t = ListKind::Tasks)]
        what: ListKind,
    },
    /// Show a task with its events, a story or a milestone
    Show {
        /// Id or unique prefix
        id: String,
    },
    /// Check the whole PM repository without changing anything
    Verify {
        /// Also check that linked commits and tags exist in the code repositories
        #[arg(long)]
        repos: bool,
        /// Also run all tests again that count as passed
        #[arg(long)]
        rerun: bool,
    },
    /// Show the versions of the tool and of the file formats
    Version,
}

#[derive(Debug, Subcommand)]
enum RepoCommand {
    /// Register a code repository
    Add { alias: String, url: String },
    /// Set the local checkout of a registered code repository
    Path { alias: String, path: PathBuf },
}

#[derive(Debug, Subcommand)]
enum MilestoneCommand {
    /// Create a milestone
    New { title: String },
}

#[derive(Debug, Subcommand)]
enum StoryCommand {
    /// Create a story
    New {
        title: String,
        #[arg(long, value_name = "ID")]
        milestone: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum TaskCommand {
    /// Create a task
    New(NewTask),
    /// Move a task to another state
    Move {
        /// Id or unique prefix
        id: String,
        state: String,
        /// Ignore guards
        #[arg(long, requires = "reason")]
        force: bool,
        /// Why the move is forced
        #[arg(long, requires = "force", value_name = "TEXT")]
        reason: Option<String>,
    },
    /// Link a commit, branch or release of the task's code repository
    Link {
        /// Id or unique prefix
        id: String,
        #[command(flatten)]
        target: LinkTarget,
    },
    /// Run the tests of a task on its current commit
    Test {
        /// Id or unique prefix
        id: String,
        /// Run only this test
        test: Option<String>,
    },
    /// Add a comment to a task
    Comment {
        /// Id or unique prefix
        id: String,
        text: String,
    },
}

/// Exactly one of these is given.
#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
struct LinkTarget {
    /// Full or abbreviated commit hash, or HEAD
    #[arg(long, value_name = "HASH")]
    commit: Option<String>,
    /// Local branch, or remote-tracking branch such as origin/main
    #[arg(long, value_name = "NAME")]
    branch: Option<String>,
    /// Tag of a release that contains the task
    #[arg(long, value_name = "TAG")]
    release: Option<String>,
}

impl LinkTarget {
    fn into_parts(self) -> Option<(LinkKind, String)> {
        let commit = self.commit.map(|value| (LinkKind::Commit, value));
        let branch = self.branch.map(|value| (LinkKind::Branch, value));
        let release = self.release.map(|value| (LinkKind::Release, value));
        commit.or(branch).or(release)
    }
}

#[derive(Debug, Args)]
struct NewTask {
    title: String,
    #[arg(long, value_name = "ID")]
    story: String,
    /// Alias of a registered code repository
    #[arg(long, value_name = "ALIAS")]
    repo: String,
    /// Name of the workflow
    #[arg(long = "type", value_name = "TYPE", default_value = "code")]
    kind: String,
    /// Task that must be completed first; may be repeated
    #[arg(long, value_name = "ID")]
    depends_on: Vec<String>,
    /// Test command, optionally with a timeout in seconds; may be repeated
    #[arg(long = "test", value_name = "ID[:SECONDS]=CMD", value_parser = parse_test)]
    tests: Vec<TestDef>,
    /// Path below contracts/; may be repeated
    #[arg(long = "contract", value_name = "PATH")]
    contracts: Vec<String>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ListKind {
    Tasks,
    Stories,
    Milestones,
}

/// `<id>=<cmd>` or `<id>:<seconds>=<cmd>`.
fn parse_test(text: &str) -> Result<TestDef, String> {
    let expected = "expected <id>=<cmd> or <id>:<seconds>=<cmd>";
    let (id, cmd) = text.split_once('=').ok_or(expected)?;
    let (id, timeout) = match id.rsplit_once(':') {
        Some((id, seconds)) => {
            let seconds = seconds.parse().ok().filter(|seconds| *seconds > 0);
            (id, Some(seconds.ok_or(expected)?))
        }
        None => (id, None),
    };
    if id.is_empty() || cmd.is_empty() {
        return Err(expected.into());
    }
    Ok(TestDef {
        id: id.into(),
        cmd: cmd.into(),
        timeout,
    })
}

/// Runs the command given on the command line and prints its result.
pub fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().collect();
    let (result, json) = match Cli::try_parse_from(&args) {
        Ok(cli) => {
            let json = cli.json;
            (commands::run(cli), json)
        }
        Err(error) => (parse_failure(&error), wants_json(&args)),
    };
    ExitCode::from(finish(result, json))
}

/// Even unusable arguments must be answered in JSON if that was requested.
fn wants_json(args: &[OsString]) -> bool {
    args.iter()
        .skip(1)
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--json")
}

fn parse_failure(error: &clap::Error) -> Result<Output, CliError> {
    let text = error.render().to_string();
    if error.kind() == ErrorKind::DisplayHelp {
        return Ok(Output {
            data: json!({ "help": text }),
            text,
        });
    }
    let message = text.trim_end().trim_start_matches("error: ");
    Err(CliError::new(ErrorCode::Usage, message, json!({})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definition_is_consistent() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn test_definitions() {
        let parsed = |text: &str| parse_test(text).map(|test| (test.id, test.timeout, test.cmd));
        assert_eq!(
            parsed("a=X=1 make"),
            Ok(("a".into(), None, "X=1 make".into()))
        );
        assert_eq!(
            parsed("a:90=make a:b"),
            Ok(("a".into(), Some(90), "make a:b".into()))
        );
        for bad in [
            "a", "=x", "a=", "", ":5=x", "a:0=x", "a:-1=x", "a:2m=x", "a:=x",
        ] {
            assert!(parse_test(bad).is_err(), "{bad}");
        }
    }
}
