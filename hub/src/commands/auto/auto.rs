//! Reads the flags of `hub auto`.

use crate::auto::{self, AutoApproval, ListScope};
use crate::commands::cli::AutoRunArg;
use crate::commands::invocation::Invocation;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct AutoArgs {
    #[command(subcommand)]
    pub step: AutoStep,
}

// The steps run in the order the `auto-run` skill gives.
#[derive(clap::Subcommand)]
pub enum AutoStep {
    /// Write the todo cards to todo.md
    ///
    /// Writes each todo card's title, project and criteria to todo.md
    /// in the run folder, and prints it. Run it first, then write
    /// run.md from it.
    #[command(after_help = "Example: hub auto todo --run /tmp/run2")]
    Todo {
        #[command(flatten)]
        run: AutoRunArg,
    },
    /// Compare run.md against the todo cards
    ///
    /// Checks that run.md names every todo card once, and prints how
    /// many cards the run works, or one line per problem. Run it after
    /// each change to run.md. With --subset, run.md may leave todo
    /// cards out.
    #[command(after_help = "Example: hub auto check --subset \\\n  --run /tmp/run2")]
    Check {
        #[command(flatten)]
        run: AutoRunArg,
        /// run.md names only some of the todo cards
        #[arg(long)]
        subset: bool,
    },
    /// Save run.md with the user's reply
    ///
    /// Saves the checked run.md with the user's reply, once. The reply
    /// has to be approve run N, word for word, unless --given says the
    /// user's own words name exactly the run's cards. Run it when the
    /// user answers the run's question. Pass --subset when run.md
    /// passed hub auto check --subset.
    #[command(after_help = "Example: hub auto approve 2 \\\n  \"approve run 2\" --run /tmp/run2")]
    Approve {
        #[command(flatten)]
        run: AutoRunArg,
        /// run.md names only some of the todo cards
        #[arg(long)]
        subset: bool,
        /// The reply is the user's own words naming exactly the run's
        /// cards, not `approve run N`
        #[arg(long)]
        given: bool,
        /// The run's number
        number: u32,
        /// The user's reply, word for word
        reply: String,
    },
    /// Write and print brief-now.md
    ///
    /// Writes brief-now.md, one line per card of the run from its
    /// worker's status file, and prints it. A card waiting on a
    /// question says (needs you). Run it when the user asks for a
    /// status update during the run.
    #[command(after_help = "Example: hub auto now --run /tmp/run2")]
    Now {
        #[command(flatten)]
        run: AutoRunArg,
    },
}

pub fn run(args: &AutoArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    let now = &invocation.now;
    match &args.step {
        AutoStep::Todo { run } => auto::run_auto_todo(tools, &invocation.find_auto_run(run)?),
        AutoStep::Check { run, subset } => {
            let scope = pick_list_scope(*subset);
            auto::run_auto_check(tools, &invocation.find_auto_run(run)?, scope)
        }
        AutoStep::Approve {
            run,
            subset,
            given,
            number,
            reply,
        } => {
            let run = invocation.find_auto_run(run)?;
            let approval = AutoApproval {
                number: *number,
                reply: reply.clone(),
                given: *given,
                scope: pick_list_scope(*subset),
            };
            auto::run_auto_approve(tools, &run, &approval, now)
        }
        AutoStep::Now { run } => auto::run_auto_now(tools, &invocation.find_auto_run(run)?, now),
    }
}

/// Returns the `ListScope` that the `--subset` flag asks for.
fn pick_list_scope(subset: bool) -> ListScope {
    if subset {
        ListScope::Subset
    } else {
        ListScope::EveryTodo
    }
}
