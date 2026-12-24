//! Milepost: a local, git-based project and task tracker.
//!
//! `DESIGN.md` is the specification; section numbers in comments refer to it.

pub mod cli;
mod git;
pub mod model;
mod output;
pub mod projection;
pub mod store;
pub mod workflow;
