//! Milepost: a local, git-based project and task tracker.
//!
//! `DESIGN.md` is the specification; section numbers in comments refer to it.

pub mod cli;
pub mod code_repos;
pub mod git;
pub mod model;
mod output;
pub mod projection;
pub mod runner;
pub mod store;
pub mod verify;
pub mod workflow;
