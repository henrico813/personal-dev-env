//! Lists the test files of the auto commands.

// `hub auto` has its own test file, named for it as every
// command's test file is.
#[expect(clippy::module_inception)]
mod auto;
