//! Lists the command files of the board capability.

// `hub board` has its own command file, named for it as every
// command file is.
#[expect(clippy::module_inception)]
pub mod board;
