//! The tests of each `hub` command and work file, in files laid out
//! as `src/` is, so `cargo test sessions::park::` runs the
//! `hub park` tests.

#[path = "../common/mod.rs"]
mod common;

mod board;
mod commands;
mod decisions;
mod external;
mod history;
mod sessions;
mod shared;
mod watch;
