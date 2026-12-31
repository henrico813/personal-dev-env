//! Lists the command files of the gate capability.

// `hub gate` has its own command file, named for it as every command
// file is.
#[expect(clippy::module_inception)]
pub mod gate;
