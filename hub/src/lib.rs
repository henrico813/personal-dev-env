//! Lists each folder of `src/` except `bin/` as a module. The tests and
//! `src/bin/docs.rs` can then call the code without running `hub`.

pub mod auto;
pub mod board;
pub mod commands;
pub mod decisions;
pub mod external;
pub mod gate;
pub mod history;
pub mod layout;
pub mod messages;
pub mod presence;
pub mod reference;
pub mod sessions;
pub mod shared;
pub mod watch;
