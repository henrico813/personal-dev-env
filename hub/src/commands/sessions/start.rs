//! Reads the flags of `hub start`.

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::external::cards::CardKey;
use crate::sessions::starting::{self, Role, StartOptions};
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct StartArgs {
    #[command(flatten)]
    pub run: RunArg,
    /// The todo card's key, such as DEMO-KB-007
    pub key: CardKey,
    /// What the worker does with the card
    #[arg(long, value_enum, default_value = "impl")]
    pub role: Role,
    /// The worker's model and effort; the default asks the
    /// routing script
    #[arg(long)]
    pub model: Option<String>,
    /// Print the handoff and start nothing
    #[arg(long)]
    pub dry_run: bool,
    /// With --dry-run, print the handoff's path and the model
    #[arg(long, requires = "dry_run")]
    pub json: bool,
}

pub fn run(args: &StartArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let options = StartOptions {
        role: args.role,
        model: args.model.clone(),
        dry_run: args.dry_run,
        json: args.json,
    };
    let run = invocation.find_run(&args.run)?;
    starting::run_start(
        &invocation.tools,
        &run,
        &args.key,
        &options,
        &invocation.now,
    )
}
