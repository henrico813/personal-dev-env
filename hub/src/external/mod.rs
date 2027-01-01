//! Holds one module per external system capabilities share. Each
//! system's calls and failures are then in one place. A capability
//! keeps a call that only it makes, as `watch`, `board`,
//! `sessions/starting.rs` and `decisions/rules/change.rs` do.

pub mod cards;
pub mod git;
pub mod github;
pub mod groomer;
pub mod herdr;
pub mod processes;
pub mod programs;
pub mod requests;
