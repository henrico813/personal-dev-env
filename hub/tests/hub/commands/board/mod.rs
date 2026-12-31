//! Lists the test files of the board commands.

// `hub board` has its own test file, named for it as every
// command's test file is.
#[expect(clippy::module_inception)]
mod board;
