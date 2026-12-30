//! Reads the flags of `hub board`.

use clap::ArgGroup;

use crate::board::{self, Hubs, ScreenSize};
use crate::commands::cli::Cli;
use crate::commands::invocation::Invocation;
use crate::shared::{HubError, Outcome};

#[derive(clap::Args)]
#[command(group(ArgGroup::new("output").args(["print", "dump", "control", "json"])))]
pub struct BoardArgs {
    /// One screen as text
    #[arg(long)]
    pub print: bool,
    /// One screen's elements as JSON
    #[arg(long)]
    pub dump: bool,
    /// Read steps from stdin
    #[arg(long, hide = true)]
    pub control: bool,
    /// One read as JSON
    #[arg(long)]
    pub json: bool,
    /// With --json, list every todo card
    // clap drops `requires` when a flag that excludes --json is
    // given, so each such flag is named here.
    #[arg(
        long,
        requires = "json",
        conflicts_with_all = ["print", "dump", "control", "listen", "send"]
    )]
    pub todo: bool,
    /// Also take steps from --send
    #[arg(long, conflicts_with = "output")]
    pub listen: bool,
    /// Do one step, print JSON
    #[arg(
        long,
        value_name = "STEP",
        conflicts_with_all = ["output", "listen"]
    )]
    pub send: Option<String>,
    /// Draw size, 40x16 default
    #[arg(
        long,
        value_name = "COLSxROWS",
        default_value = "40x16",
        hide_default_value = true,
        requires = "output",
        conflicts_with = "json"
    )]
    pub size: ScreenSize,
}

pub fn run(args: &BoardArgs, cli: &Cli, invocation: &Invocation<'_>) -> Result<Outcome, HubError> {
    let tools = &invocation.tools;
    // The board shows every hub, so it ignores `HUB_RUN`, which
    // names one.
    let hubs = Hubs::Live(invocation.local_state.clone());
    let time_zone = invocation.now.time_zone().clone();
    if let Some(step) = &args.send {
        board::send_step(tools.state_folder, step)
    } else if args.print {
        board::print_board(tools, &hubs, &time_zone, args.size)
    } else if args.dump {
        board::dump_board(tools, &hubs, &time_zone, args.size)
    } else if args.json {
        board::print_board_json(tools, &hubs, &time_zone, args.todo)
    } else if args.control {
        let mut input = (invocation.open_input)();
        let mut output = std::io::stdout().lock();
        board::control_board(tools, &hubs, &time_zone, args.size, &mut input, &mut output)
    } else {
        board::run_board(
            (invocation.read_owned_tools)(cli),
            hubs,
            time_zone,
            args.listen,
        )
    }
}
