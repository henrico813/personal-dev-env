//! Lists the command files of the watch capability.

pub mod next;
pub mod wait;
// `hub watch` has its own command file, named for it as every
// command file is.
#[expect(clippy::module_inception)]
pub mod watch;
