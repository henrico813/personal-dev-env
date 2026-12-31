//! Lists the test files of the watch commands.

mod next;
mod wait;
// `hub watch` has its own test file, named for it as every
// command's test file is.
#[expect(clippy::module_inception)]
mod watch;
