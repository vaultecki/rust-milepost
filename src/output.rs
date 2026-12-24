//! The stable output contract for scripts and agents (section 12.3), described
//! in `docs/cli.md`: JSON envelope, error codes and exit codes.

use std::io::{self, Write};

use serde::Serialize;
use serde_json::{Value, json};

use crate::code_repos::CodeRepoError;
use crate::git::GitError;
use crate::model::FormatError;
use crate::runner::RunError;
use crate::store::{ContractError, InitError, PmNotFound, PrefixError, StoreError};
use crate::workflow::{GuardFailure, GuardFailureReason, MoveError};

/// The result of a successful command, for programs and for people.
pub(crate) struct Output {
    pub data: Value,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum ErrorCode {
    IoError,
    SchemaError,
    AlreadyInitialized,
    AlreadyExists,
    WorkflowUnavailable,
    Usage,
    InvalidArgument,
    ActorUnknown,
    PmNotFound,
    NotFound,
    AmbiguousId,
    InvalidTransition,
    GuardFailed,
    RepoUnavailable,
    CommitNotFound,
    ContractUnavailable,
    Interrupted,
    TestFailed,
    Unsupported,
    VerifyFailed,
}

impl ErrorCode {
    pub fn exit_code(self) -> u8 {
        match self {
            Self::IoError
            | Self::SchemaError
            | Self::AlreadyInitialized
            | Self::AlreadyExists
            | Self::WorkflowUnavailable
            | Self::ContractUnavailable
            | Self::Interrupted
            | Self::Unsupported => 1,
            Self::Usage | Self::InvalidArgument | Self::ActorUnknown => 2,
            Self::PmNotFound | Self::NotFound | Self::AmbiguousId => 3,
            Self::InvalidTransition | Self::GuardFailed => 4,
            Self::VerifyFailed => 5,
            Self::RepoUnavailable | Self::CommitNotFound => 6,
            Self::TestFailed => 7,
        }
    }
}

#[derive(Debug)]
pub(crate) struct CliError {
    pub code: ErrorCode,
    pub message: String,
    /// Always a JSON object.
    pub details: Value,
    /// Printed on stdout for people, before the message.
    pub report: Option<Box<str>>,
}

impl CliError {
    pub fn new(code: ErrorCode, message: impl Into<String>, details: Value) -> Self {
        Self {
            code,
            message: message.into(),
            details,
            report: None,
        }
    }
}

impl From<PmNotFound> for CliError {
    fn from(error: PmNotFound) -> Self {
        let path = match &error {
            PmNotFound::NoMarker { path, .. } => path,
            PmNotFound::NotInParents { start } => start,
        };
        let details = json!({ "path": path.to_string_lossy() });
        Self::new(ErrorCode::PmNotFound, error.to_string(), details)
    }
}

impl From<PrefixError> for CliError {
    fn from(error: PrefixError) -> Self {
        let message = error.to_string();
        match error {
            PrefixError::NotFound(id) => {
                Self::new(ErrorCode::NotFound, message, json!({ "id": id }))
            }
            PrefixError::Ambiguous { prefix, matches } => Self::new(
                ErrorCode::AmbiguousId,
                message,
                json!({ "id": prefix, "matches": matches }),
            ),
        }
    }
}

impl From<StoreError> for CliError {
    fn from(error: StoreError) -> Self {
        let mut details = json!({});
        if let Some(path) = error.path() {
            details["path"] = path.to_string_lossy().into();
        }
        let code = match &error {
            StoreError::Read { .. } | StoreError::Write { .. } => ErrorCode::IoError,
            StoreError::Format { source, .. } => {
                details["violations"] = violations(source);
                ErrorCode::SchemaError
            }
            StoreError::Rejected { source, .. } => {
                details["violations"] = violations(source);
                ErrorCode::InvalidArgument
            }
            StoreError::LocationMismatch { .. } | StoreError::UnexpectedName { .. } => {
                ErrorCode::SchemaError
            }
            StoreError::EventExists { .. } => ErrorCode::AlreadyExists,
            StoreError::TaskNotFound(id) => {
                details["id"] = json!(id);
                ErrorCode::NotFound
            }
        };
        Self::new(code, error.to_string(), details)
    }
}

fn violations(error: &FormatError) -> Value {
    match error {
        FormatError::Json(message) => json!([{ "field": "", "message": message }]),
        FormatError::UnsupportedVersion { .. } => {
            json!([{ "field": "/schema", "message": error.to_string() }])
        }
        FormatError::Invalid(violations) => violations
            .iter()
            .map(|violation| json!({ "field": violation.field, "message": violation.message }))
            .collect(),
    }
}

impl From<InitError> for CliError {
    fn from(error: InitError) -> Self {
        let message = error.to_string();
        match error {
            InitError::AlreadyInitialized(path) => Self::new(
                ErrorCode::AlreadyInitialized,
                message,
                json!({ "path": path.to_string_lossy() }),
            ),
            InitError::Store(error) => error.into(),
        }
    }
}

impl From<ContractError> for CliError {
    fn from(error: ContractError) -> Self {
        let (ContractError::Path { contract, .. }
        | ContractError::Symlink { contract, .. }
        | ContractError::NotAFile { contract }
        | ContractError::Io { contract, .. }) = &error;
        let details = json!({ "contract": contract });
        Self::new(ErrorCode::InvalidArgument, error.to_string(), details)
    }
}

impl From<CodeRepoError> for CliError {
    fn from(error: CodeRepoError) -> Self {
        let message = error.to_string();
        match error {
            CodeRepoError::Store(error) => error.into(),
            CodeRepoError::NoPath(alias) => Self::new(
                ErrorCode::RepoUnavailable,
                message,
                json!({ "repo": alias }),
            ),
            CodeRepoError::Git { alias, source } => {
                let (code, details) = match source {
                    GitError::CommitNotFound(value)
                    | GitError::BranchNotFound(value)
                    | GitError::TagNotFound(value) => (
                        ErrorCode::CommitNotFound,
                        json!({ "repo": alias, "value": value }),
                    ),
                    GitError::NotARepository { path, .. } => (
                        ErrorCode::RepoUnavailable,
                        json!({ "repo": alias, "path": path.to_string_lossy() }),
                    ),
                    GitError::Unavailable(_) | GitError::Failed(_) => {
                        (ErrorCode::RepoUnavailable, json!({ "repo": alias }))
                    }
                };
                Self::new(code, message, details)
            }
        }
    }
}

impl From<RunError> for CliError {
    fn from(error: RunError) -> Self {
        let message = error.to_string();
        match error {
            RunError::Contract(error) => Self {
                code: ErrorCode::ContractUnavailable,
                ..error.into()
            },
            RunError::CodeRepo(error) => error.into(),
            RunError::Store(error) => error.into(),
            RunError::Signals(_) => Self::new(ErrorCode::IoError, message, json!({})),
            RunError::Unsupported => Self::new(ErrorCode::Unsupported, message, json!({})),
            RunError::Interrupted => Self::new(ErrorCode::Interrupted, message, json!({})),
        }
    }
}

impl From<MoveError> for CliError {
    fn from(error: MoveError) -> Self {
        let (code, details) = match &error {
            MoveError::TaskNotFound(id) => (ErrorCode::NotFound, json!({ "id": id })),
            MoveError::EventsUnreadable { task, paths } => {
                let paths: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
                (
                    ErrorCode::SchemaError,
                    json!({ "id": task, "paths": paths }),
                )
            }
            MoveError::WorkflowUnavailable(kind) => {
                (ErrorCode::WorkflowUnavailable, json!({ "type": kind }))
            }
            MoveError::UnknownState { to, states } => (
                ErrorCode::InvalidTransition,
                json!({ "to": to, "allowed": states }),
            ),
            MoveError::InvalidTransition { from, to, allowed } => (
                ErrorCode::InvalidTransition,
                json!({ "from": from, "to": to, "allowed": allowed }),
            ),
            MoveError::ResolutionNeedsForce { heads, to, allowed } => (
                ErrorCode::InvalidTransition,
                json!({ "heads": heads, "to": to, "allowed": allowed }),
            ),
            MoveError::GuardsFailed { from, to, failures } => {
                let failures: Vec<Value> = failures.iter().map(guard_failure).collect();
                (
                    ErrorCode::GuardFailed,
                    json!({ "from": from, "to": to, "failures": failures }),
                )
            }
            MoveError::MissingReason => (ErrorCode::InvalidArgument, json!({})),
        };
        Self::new(code, error.to_string(), details)
    }
}

fn guard_failure(failure: &GuardFailure) -> Value {
    let mut value = json!({ "guard": failure.guard, "message": failure.reason.to_string() });
    match &failure.reason {
        GuardFailureReason::UnmetDependencies(ids) => value["dependencies"] = json!(ids),
        GuardFailureReason::TestsNotPassed(tests) => value["tests"] = json!(tests),
        _ => {}
    }
    value
}

/// Prints the result of a command and returns the exit code.
pub(crate) fn finish(result: Result<Output, CliError>, json: bool) -> u8 {
    let code = result
        .as_ref()
        .err()
        .map_or(0, |error| error.code.exit_code());
    let printed = match result {
        Ok(output) if json => print_json(&json!({ "ok": true, "data": output.data })),
        Ok(output) => write!(io::stdout(), "{}", output.text),
        Err(error) if json => print_json(&json!({
            "ok": false,
            "error": { "code": error.code, "message": error.message, "details": error.details },
        })),
        Err(error) => write!(io::stdout(), "{}", error.report.unwrap_or_default())
            .and_then(|()| writeln!(io::stderr(), "error: {}", error.message)),
    };
    match printed {
        Ok(()) => code,
        // The reader has seen enough, as in `milepost list | head`.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => code,
        Err(error) => {
            let _ = writeln!(io::stderr(), "error: cannot write the output: {error}");
            code.max(ErrorCode::IoError.exit_code())
        }
    }
}

fn print_json(value: &Value) -> io::Result<()> {
    writeln!(io::stdout(), "{value}")
}

/// Never part of the JSON output.
pub(crate) fn warn(message: impl std::fmt::Display) {
    let _ = writeln!(io::stderr(), "warning: {message}");
}

/// Progress of commands that take a while. Never part of the JSON output.
#[cfg(unix)]
pub(crate) fn note(message: impl std::fmt::Display) {
    let _ = writeln!(io::stderr(), "{message}");
}
