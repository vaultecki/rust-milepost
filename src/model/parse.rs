//! Turns file contents into model types. Every file type goes through the same
//! steps: JSON syntax, `schema` version, JSON schema, then the rules a JSON
//! schema cannot express.

use std::fmt;
use std::sync::LazyLock;

use jsonschema::Validator;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{Event, LocalConfig, Marker, Milestone, Repos, SCHEMA_VERSION, Story, Task, Workflow};

/// A broken rule and the place where it is broken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// JSON pointer; empty for the whole document.
    pub field: String,
    pub message: String,
}

impl Violation {
    pub(super) fn new(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.field.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.field, self.message)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FormatError {
    #[error("not valid JSON: {0}")]
    Json(String),
    #[error(
        "/schema: version {found} is newer than this milepost supports (expected {SCHEMA_VERSION})"
    )]
    UnsupportedVersion { found: Value },
    #[error("{}", join(.0))]
    Invalid(Vec<Violation>),
}

fn join(violations: &[Violation]) -> String {
    let texts: Vec<String> = violations.iter().map(Violation::to_string).collect();
    texts.join("; ")
}

mod sealed {
    use super::{Validator, Violation};

    pub trait Format {
        fn validator() -> &'static Validator;
        fn check(&self) -> Vec<Violation> {
            Vec::new()
        }
    }
}

/// A file type with a JSON schema in `schemas/`.
pub trait FileFormat: DeserializeOwned + sealed::Format {}

macro_rules! file_format {
    ($type:ty, $schema:literal $(, $check:path)?) => {
        impl sealed::Format for $type {
            fn validator() -> &'static Validator {
                static VALIDATOR: LazyLock<Validator> = LazyLock::new(|| {
                    compile(include_str!(concat!("../../schemas/v1/", $schema, ".schema.json")))
                });
                &VALIDATOR
            }
            $(fn check(&self) -> Vec<Violation> {
                $check(self)
            })?
        }
        impl FileFormat for $type {}
    };
}

file_format!(Marker, "milepost");
file_format!(Repos, "repos");
file_format!(LocalConfig, "local");
file_format!(Milestone, "milestone");
file_format!(Story, "story");
file_format!(Task, "task", Task::check);
file_format!(Event, "event");
file_format!(Workflow, "workflow", Workflow::check);

/// Only ever sees the schemas compiled into the binary, never user input.
#[allow(clippy::expect_used)]
fn compile(schema: &str) -> Validator {
    let schema: Value = serde_json::from_str(schema).expect("embedded schema is valid JSON");
    jsonschema::validator_for(&schema).expect("embedded schema is a valid JSON schema")
}

pub fn parse<T: FileFormat>(bytes: &[u8]) -> Result<T, FormatError> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| FormatError::Json(error.to_string()))?;

    // Checked first: a newer version may break any other rule as well.
    if let Some(found) = value.get("schema")
        && found
            .as_f64()
            .is_some_and(|v| v > f64::from(SCHEMA_VERSION))
    {
        return Err(FormatError::UnsupportedVersion {
            found: found.clone(),
        });
    }

    let violations: Vec<Violation> = T::validator()
        .iter_errors(&value)
        .map(|error| Violation::new(error.instance_path().to_string(), error.to_string()))
        .collect();
    if !violations.is_empty() {
        return Err(FormatError::Invalid(violations));
    }

    // Parsed from the bytes again instead of from `value`, because `value` has
    // already dropped duplicate keys, which serde reports for known fields.
    let parsed: T = serde_json::from_slice(bytes)
        .map_err(|error| FormatError::Invalid(vec![Violation::new("", error.to_string())]))?;
    let violations = parsed.check();
    if violations.is_empty() {
        Ok(parsed)
    } else {
        Err(FormatError::Invalid(violations))
    }
}
