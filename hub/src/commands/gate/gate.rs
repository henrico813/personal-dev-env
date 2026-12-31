//! Reads the flags of `hub gate`.

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::external::cards::CardKey;
use crate::gate::{self, PromoteCall, VerifyCall};
use crate::shared::{HubError, Outcome};
use crate::watch::jobs;

#[derive(clap::Args)]
pub struct GateArgs {
    #[command(subcommand)]
    pub step: GateStep,
}

#[derive(clap::Subcommand)]
pub enum GateStep {
    /// Run the card's checks here
    ///
    /// Runs each check of the project's check profile in this linked
    /// worktree and saves the result with the tree of HEAD. It exits
    /// 3 when a check fails. A worker runs it before it reports done.
    #[command(after_help = "Example: hub gate verify DEMO-12")]
    Verify {
        key: CardKey,
        #[command(flatten)]
        run: RunArg,
    },
    /// Save your review of the card
    ///
    /// Saves the verdict of your newest report's review block with the
    /// tree of the commit it names. A reviewer runs it from any folder
    /// after hub report; one of the card's workers is refused.
    #[command(after_help = "Example: hub gate review DEMO-12")]
    Review {
        key: CardKey,
        #[command(flatten)]
        run: RunArg,
    },
    /// Move the card to in-review
    ///
    /// Moves an active card to in-review when its checks and an
    /// approved review ran on the tree of HEAD in its worktree, and
    /// exits 3 with the first gate rule that fails. Run it from any
    /// folder.
    #[command(after_help = "Example: hub gate promote DEMO-12 \\\n  --review")]
    Promote {
        key: CardKey,
        /// Move the card to in-review, the one stage the gate guards
        #[arg(long, required = true)]
        review: bool,
        /// Move past the gate for this reason; only the user asks for it
        #[arg(long, value_name = "REASON")]
        override_reason: Option<String>,
        /// Pass the in-review limit, with this reason in the card's log
        #[arg(long, value_name = "TEXT")]
        why: Option<String>,
        #[command(flatten)]
        run: RunArg,
    },
    /// Show the card's gate record and rules
    ///
    /// Prints the record and each gate rule with ok or fail, and
    /// changes nothing. Without a check profile it prints that the
    /// card has no gate.
    #[command(after_help = "Example: hub gate check DEMO-12")]
    Check {
        key: CardKey,
        #[command(flatten)]
        run: RunArg,
    },
    /// Give a stalled card two more fix rounds
    ///
    /// Sets the card's correction rounds back to 0, so a card at its
    /// correction limit is no longer stalled. Only the user runs it.
    #[command(after_help = "Example: hub gate reset DEMO-12")]
    Reset { key: CardKey },
}

pub fn run(args: &GateArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    match &args.step {
        GateStep::Verify { key, run } => {
            let run = invocation.find_run(run)?;
            let folder = invocation.read_current_folder()?;
            // A stop signal ends the running check's whole group, not
            // only `hub`.
            let stop = jobs::catch_stop_signals()?;
            let call = VerifyCall {
                key,
                folder: &folder,
                factory_file: &invocation.factory_file,
                now: invocation.now.timestamp(),
                stop: &stop,
            };
            gate::verify_gate(tools, &run, &call)
        }
        GateStep::Review { key, run } => {
            let run = invocation.find_run(run)?;
            gate::record_review(tools, &run, key, invocation.now.timestamp())
        }
        GateStep::Promote {
            key,
            review: _,
            override_reason,
            why,
            run,
        } => {
            let run = invocation.find_run(run)?;
            let call = PromoteCall {
                key,
                factory_file: &invocation.factory_file,
                now: invocation.now.timestamp(),
                override_reason: override_reason.as_deref(),
                why: why.as_deref(),
            };
            gate::promote_card(tools, &run, &call)
        }
        GateStep::Check { key, run } => {
            let run = invocation.find_run(run)?;
            gate::print_gate_rules(tools, &run, key, &invocation.factory_file)
        }
        GateStep::Reset { key } => gate::reset_rounds(tools, key),
    }
}
