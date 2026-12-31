//! Lists the command files of the auto capability.

// `hub auto` has its own command file, named for it as every
// command file is.
#[expect(clippy::module_inception)]
pub mod auto;
