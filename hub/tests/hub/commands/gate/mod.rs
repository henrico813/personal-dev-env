//! Lists the test file of the gate commands.

// `hub gate` has its own test file, named for it as every command's
// test file is.
#[expect(clippy::module_inception)]
mod gate;
