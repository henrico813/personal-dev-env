//! Reads the flags of `hub goals`.

use std::path::{Path, PathBuf};

use crate::commands::invocation::Invocation;
use crate::decisions::goals::{self, GoalChange};
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct GoalsArgs {
    #[command(subcommand)]
    pub command: Option<GoalsCommand>,
}

#[derive(clap::Subcommand)]
pub enum GoalsCommand {
    /// Ask the user to add a goal
    ///
    /// Asks the user in the Herdr popup or on the phone, and adds GOAL
    /// to the goals of PROJECT after a yes. Exit 3 means no answer yet;
    /// run the same command again later. Any other exit above 0 prints
    /// what to do.
    #[command(after_help = "Example: hub goals add Demo \\\n  ~/notes/DESIGN-Demo.md")]
    Add {
        /// Ask again after exit 5
        #[arg(long)]
        retry: bool,
        /// The project, as hub goals names it
        #[arg(value_name = "PROJECT")]
        project: String,
        /// The goal note's whole path
        #[arg(value_name = "GOAL")]
        goal: PathBuf,
    },
    /// Ask the user to remove goal N
    ///
    /// N is the goal's number under PROJECT in hub goals. Prints the
    /// goal it names, asks the user, and takes it out after a yes.
    /// Exit 3 means no answer yet; run the same command again later.
    /// Any other exit above 0 prints what to do.
    #[command(after_help = "Example: hub goals remove Demo 2")]
    Remove {
        /// Ask again after exit 5
        #[arg(long)]
        retry: bool,
        /// The project, as hub goals names it
        #[arg(value_name = "PROJECT")]
        project: String,
        /// The goal's number under PROJECT in hub goals
        #[arg(value_name = "N", value_parser = parse_goal_number)]
        number: usize,
    },
}

pub fn run(args: &GoalsArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    let (change, retry) = match &args.command {
        None => return goals::run_goals(tools),
        Some(GoalsCommand::Add {
            retry,
            project,
            goal,
        }) => {
            let change = GoalChange::Add {
                project: project.clone(),
                goal: goal.clone(),
            };
            (change, *retry)
        }
        Some(GoalsCommand::Remove {
            retry,
            project,
            number,
        }) => {
            let change = GoalChange::Remove {
                project: project.clone(),
                number: *number,
            };
            (change, *retry)
        }
    };
    // pdev's `request` asks the user and runs `hub approval` after a yes.
    let program = Path::new("request");
    goals::run_goal_change(tools, &change, retry, program, &invocation.now)
}

/// Reads the N of `hub goals remove PROJECT N`.
fn parse_goal_number(text: &str) -> Result<usize, String> {
    text.parse().map_err(|_| {
        format!(
            "'{text}' is not a goal's number. N is a number from the list that hub goals \
             prints. Run hub goals to read the numbers."
        )
    })
}
