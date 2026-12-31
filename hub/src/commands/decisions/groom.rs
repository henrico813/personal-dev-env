//! Reads the flags of `hub groom`.

use crate::commands::invocation::Invocation;
use crate::decisions::grooming::{self, GroomOptions};
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct GroomArgs {
    /// The project, as hub-projects.toml names it, or each one that
    /// lists goals when left out
    #[arg(long, value_name = "NAME")]
    pub project: Option<String>,
    /// Save at most N proposals, from 1 to 3
    ///
    /// A run never brings the waiting proposals past 5.
    #[arg(
        long,
        value_name = "N",
        default_value_t = 3,
        value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(1..=3)
    )]
    pub max: usize,
    /// Print the proposals and save nothing
    ///
    /// It saves, removes or changes no proposal. It still asks the
    /// routing script, which logs its pick and probes the model with a
    /// one-line prompt, and it starts the groomer.
    #[arg(long)]
    pub dry_run: bool,
}

pub fn run(args: &GroomArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let options = GroomOptions {
        project: args.project.as_deref(),
        max: args.max,
        dry_run: args.dry_run,
    };
    grooming::run_groom(&invocation.tools, &options, &invocation.now)
}
