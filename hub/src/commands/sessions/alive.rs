//! Reads the flags of `hub alive`.

use crate::commands::invocation::Invocation;
use crate::external::programs::SessionRef;
use crate::sessions::liveness;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct AliveArgs {
    /// The OpenCode session ID, or a Pi session file, which hub
    /// cannot read yet
    pub session: String,
}

pub fn run(args: &AliveArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let typed_id = &args.session;
    let session = SessionRef::from_typed_id(typed_id).ok_or_else(|| {
        HubError::Usage(format!(
            "hub knows no program whose session IDs look like {typed_id}"
        ))
    })?;
    liveness::run_alive(&invocation.tools, &session, &invocation.now)
}
