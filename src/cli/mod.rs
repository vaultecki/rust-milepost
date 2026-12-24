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

use crate::model::LinkKind;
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
    /// Test command; may be repeated
    #[arg(long = "test", value_name = "ID=CMD", value_parser = parse_test)]
    tests: Vec<(String, String)>,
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

fn parse_test(text: &str) -> Result<(String, String), String> {
    match text.split_once('=') {
        Some((id, cmd)) if !id.is_empty() && !cmd.is_empty() => Ok((id.into(), cmd.into())),
        _ => Err("expected <id>=<cmd>".into()),
    }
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
    fn tests_are_split_at_the_first_equals_sign() {
        assert_eq!(
            parse_test("a=X=1 make"),
            Ok(("a".into(), "X=1 make".into()))
        );
        for bad in ["a", "=x", "a=", ""] {
            assert!(parse_test(bad).is_err(), "{bad}");
        }
    }
}
