//! Lists the twelve folders as modules, so the tests in `tests/` can
//! call each command directly instead of through the binary.

pub mod auto;
pub mod board;
pub mod commands;
pub mod decisions;
pub mod external;
pub mod history;
pub mod layout;
pub mod messages;
pub mod presence;
pub mod sessions;
pub mod shared;
pub mod watch;
