//! Decides which transitions are allowed. Works on derived state from
//! [`crate::projection`] and computes none itself.

mod engine;
mod guards;

pub(crate) use engine::rule_between;
pub use engine::{Force, MoveError, MoveRequest, plan_move};
pub use guards::{CommitGraph, CommitGraphError, GuardFailure, GuardFailureReason};
