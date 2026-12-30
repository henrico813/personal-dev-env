//! Reads the flags of `hub rules`.

use std::path::{Path, PathBuf};

use crate::commands::cli::RunArg;
use crate::commands::invocation::Invocation;
use crate::decisions::rules::{self, RuleChange};
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
pub struct RulesArgs {
    /// The hub's run folder
    #[arg(long, value_name = "DIR", global = true)]
    pub run: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Option<RulesCommand>,
}

#[derive(clap::Subcommand)]
pub enum RulesCommand {
    /// Move ended rules to rules-archive.md
    ///
    /// Appends the ended rules to rules-archive.md, rewrites rules.md
    /// without them and takes their hashes out of
    /// rules-approved.json. It follows no link at rules-archive.md or
    /// rules.md.lock.
    Prune,
    /// Ask the user to add a rule
    ///
    /// Asks the user in the Herdr popup or on the phone, and writes
    /// the rule after a yes. Exit 3 means no answer yet; run the same
    /// command again later. Any other exit above 0 prints what to do.
    #[command(after_help = "Example: hub rules add \\\n  \"keep app logs for a day\"

RULE is the rule's text with no
leading dash. It may end in a tag,
as hub rules --help shows.")]
    Add {
        /// Ask again after exit 5
        #[arg(long)]
        retry: bool,
        /// The rule's text
        #[arg(value_name = "RULE", allow_hyphen_values = true)]
        rule: String,
    },
    /// Ask the user to replace rule N
    ///
    /// N is the rule's number in hub rules. Prints the rule it names,
    /// asks the user, and after a yes moves that rule to
    /// rules-archive.md and adds RULE at the end of the list. Exit 3
    /// means no answer yet; run the same command again later. Any
    /// other exit above 0 prints what to do.
    #[command(after_help = "Example: hub rules change 2 \\\n  \"keep app logs for a week\"")]
    Change {
        /// Ask again after exit 5
        #[arg(long)]
        retry: bool,
        /// The rule's number in hub rules
        #[arg(value_name = "N", value_parser = parse_rule_number)]
        number: usize,
        /// The new text, with no leading dash
        #[arg(value_name = "RULE", allow_hyphen_values = true)]
        rule: String,
    },
    /// Ask the user to end rule N
    ///
    /// N is the rule's number in hub rules. Prints the rule it names,
    /// asks the user, and after a yes moves it to rules-archive.md.
    /// Exit 3 means no answer yet; run the same command again later.
    /// Any other exit above 0 prints what to do.
    #[command(after_help = "Example: hub rules end 2")]
    End {
        /// Ask again after exit 5
        #[arg(long)]
        retry: bool,
        /// The rule's number in hub rules
        #[arg(value_name = "N", value_parser = parse_rule_number)]
        number: usize,
    },
    /// Copy old rules, or approve hand-written
    ///
    /// With RUN, copies each live rule the user approved in that old
    /// run folder into this run, asks nothing, and prints how many it
    /// copied and why it left the others out. With no RUN, asks the
    /// user once to approve each rule that rules.md holds with no
    /// approval, such as one written by hand. Exit 3 means no answer
    /// yet; run the same command again later. Any other exit above 0
    /// prints what to do.
    #[command(
        after_help = "Example: hub rules import \\\n  ~/.local/state/herdr-hub.c1a

A RUN that is no whole path is read
from the folder this command runs in,
not from --run."
    )]
    Import {
        /// Ask again after exit 5
        #[arg(long, conflicts_with = "from")]
        retry: bool,
        /// An old hub's run folder to copy from
        #[arg(value_name = "RUN")]
        from: Option<PathBuf>,
    },
}

pub fn run(args: &RulesArgs, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    let now = &invocation.now;
    let run = invocation.find_run(&RunArg {
        run: args.run.clone(),
    })?;
    let (change, retry) = match &args.command {
        None => return rules::run_rules(tools, &run, now.date(), false),
        Some(RulesCommand::Prune) => {
            return rules::run_rules(tools, &run, now.date(), true);
        }
        Some(RulesCommand::Add { retry, rule }) => (RuleChange::Add { rule: rule.clone() }, *retry),
        Some(RulesCommand::Change {
            retry,
            number,
            rule,
        }) => {
            let change = RuleChange::Change {
                number: *number,
                rule: rule.clone(),
            };
            (change, *retry)
        }
        Some(RulesCommand::End { retry, number }) => (RuleChange::End { number: *number }, *retry),
        Some(RulesCommand::Import {
            from: Some(old), ..
        }) => return rules::copy_approved_rules(tools, old, &run, now.date()),
        Some(RulesCommand::Import { retry, from: None }) => (RuleChange::Import, *retry),
    };
    // pdev's `request` asks the user and runs `hub approval` after a yes.
    rules::run_rule_change(tools, &run, &change, retry, Path::new("request"), now)
}

/// Reads the N of `hub rules change N` and `end N`.
fn parse_rule_number(text: &str) -> Result<usize, String> {
    text.parse().map_err(|_| {
        format!(
            "'{text}' is not a rule's number. N is a number from the list that hub rules \
             prints. Run hub rules to read the numbers."
        )
    })
}
