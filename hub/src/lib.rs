//! Lists each folder of `src/` except `bin/` as a module, so the tests
//! and `src/bin/docs.rs` can call the code without running `hub`.

pub mod auto;
pub mod board;
pub mod commands;
pub mod decisions;
pub mod external;
pub mod history;
pub mod layout;
pub mod messages;
pub mod presence;
pub mod reference;
pub mod sessions;
pub mod shared;
pub mod watch;
