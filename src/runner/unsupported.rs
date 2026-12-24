use super::{Interrupt, Job, Run, RunError};
use crate::model::{TestDef, TestResult};

impl Interrupt {
    pub fn on_signals() -> Result<Self, RunError> {
        Err(RunError::Unsupported)
    }
}

pub fn run_tests(_: Job<'_>, _: &str, _: &[TestDef], _: &Interrupt) -> Result<Vec<Run>, RunError> {
    Err(RunError::Unsupported)
}

pub fn try_tests(
    _: Job<'_>,
    _: &[TestDef],
    _: &Interrupt,
) -> Result<Vec<(String, TestResult, Option<i32>)>, RunError> {
    Err(RunError::Unsupported)
}
