//! Reads the command line into a `Command`. Read `parse_command`
//! first.

use std::error::Error as _;
use std::path::PathBuf;

use clap::Parser;
use clap::error::ErrorKind;

use crate::commands::{
    auto, board, decisions, history, layout, messages, presence, sessions, watch,
};
use crate::shared::HubError;

// clap turns each `///` line on `Cli`, `Command`, `RunArg` and their
// fields into the help text users see, so those lines are written for
// the user. Notes for maintainers use `//`.
//
// A command's first `///` line is its line in `hub --help`. The
// paragraph after it shows in `hub COMMAND --help` and says what the
// command does and when to use it. `max_term_width` makes clap wrap
// help at 40 columns to fit a phone screen. clap splits a long example
// at any space, so wrap examples by hand with a shell `\`.

/// Watch, message and tidy a hub's sessions.
#[derive(Parser)]
#[command(
    name = "hub",
    // `build.rs` sets this from `RELEASE_VERSION`, the newest `hub-v` tag
    // or Cargo.toml.
    version = env!("HUB_BUILD_VERSION"),
    override_usage = "hub [--machine LABEL] COMMAND ...",
    max_term_width = 40,
    // clap cannot mark the commands that take a run folder, so this
    // list is written by hand. Each line repeats a command's first `///`
    // line, and `hub_help_list_matches_each_command` fails when they
    // differ. clap starts `{after-help}` with a blank line of its own.
    help_template = "\
usage: {usage}

{about-with-newline}
Commands marked * use --run DIR, else
$HUB_RUN, else the run folder of the
hub running on this machine, else the
one used last.

  status*  Each session and its state
  next*    Wait for news, print one line
  watch    Catch stalled workers
  send*    Deliver, or hold until free
  at*      Send a message later today
  read*    Print and archive a report
  report*  Write your report (workers)
  inbox*   Print held messages (workers)
  wait*    Wake me after a job (workers)
  note*    Add a timed line to notes.md
  brief*   What waits on the user
  waiting* Open questions, Q1 to Q9
  rules*   List or change the rules
  approval Check or write a rule change
  ask      Put a question on a card
  answer   Save the user's answer
  picks    List, add and change picks
  away     Save that the user is away
  back     Save that the user is back
  typed    Print what the user typed
  week     Count last week's messages
  transcript Print a session as JSON
  usage    Print a day's model steps
  handoff* Start the next hub
  start*   Put a worker on a todo card
  launch*  Start a worker from a handoff
  adopt*   Take on an old hub or worker
  clean*   Close and park finished tabs
  park*    Close one tab, keep its ID
  stop*    Close one worker's tab now
  auto     The steps of an auto run
  flag     Mark a pane \"needs you\"
  unflag   Clear the \"needs you\" mark
  alive    Is an OpenCode session alive
  requests Approval requests and state
  go       Show a tab or the next hub
  gather   Put hubs at the sidebar top
  desk     Make the user's desk
  restore  Put back hubs and desk
  board    Cards, sessions and gauges{after-help}",
    after_help = "\
hub COMMAND --help says what one does,
when to use it, and gives an example.

Exit: 0 done, 1 a tool failed,
2 wrong usage, 3 not done."
)]
pub struct Cli {
    /// Send Herdr calls to the SSH machine saved in Herdr as LABEL
    #[arg(long, value_name = "LABEL")]
    pub machine: Option<String>,
    #[command(subcommand)]
    pub command: Command,
}

// The run folder, shared by every command that takes one. `None`
// falls back to `HUB_RUN`, then to the running hub's folder, then
// to the one used last, in
// `shared::run_folder_search::find_run_folder`.
#[derive(clap::Args)]
pub struct RunArg {
    /// The hub's run folder
    #[arg(long, value_name = "DIR")]
    pub run: Option<PathBuf>,
}

// The folder of an auto run, for each `AutoStep`. The user's usual
// hub runs these steps while its own `run_next` holds its own
// folder's lock, so a search would find the wrong folder. `None` falls
// back to `HUB_RUN` only, and in that hub's pane `HUB_RUN` names the
// same wrong folder, so the steps need `--run`.
#[derive(clap::Args)]
pub struct AutoRunArg {
    /// The auto run's folder
    #[arg(long, value_name = "DIR")]
    pub run: Option<PathBuf>,
}

#[derive(clap::Subcommand)]
pub enum Command {
    /// Each session and its state
    ///
    /// Prints the hub's own line, the board line, a count per state,
    /// the unread reports, then one row per session. STATE says where
    /// it stands, such as hub when it waits on the hub, or you when it
    /// waits on the user. WHY says why. Run it at the start of each hub
    /// turn. It works with --machine.
    #[command(after_help = "Example: hub status --json")]
    Status(sessions::status::StatusArgs),
    /// Wait for news, print one line
    ///
    /// Waits until something needs the hub, such as a new report, a
    /// blocked session or a finished one. Then it prints one line and
    /// exits. A hub keeps one running in the background and starts it
    /// again after each line. A newer one makes an older one exit.
    #[command(after_help = "Example: hub next --timeout 600")]
    Next(watch::next::NextArgs),
    /// Catch stalled workers
    ///
    /// One watch per machine prods a worker idle 10 minutes that owes a
    /// report and marks a blocked worker "needs you". A report that
    /// waits 10 minutes reaches the next hub next as missed report, or
    /// the phone when the hub is gone. A hub runs hub watch start once.
    /// hub report restarts a dead watch.
    #[command(after_help = "Example: hub watch start")]
    Watch(watch::watch::WatchArgs),
    /// Deliver, or hold until free
    ///
    /// Sends a message to a session at once when it can take it.
    /// Otherwise the hub holds it, and hub next sends it later, oldest
    /// first. A parked session first reopens in a new tab. Use it for
    /// every message to a session, and --file for long text. It works
    /// with --machine.
    #[command(after_help = "Example: hub send docs-fix \\\n  --file /tmp/msg.md")]
    Send(messages::send::SendArgs),
    /// Send a message later today
    ///
    /// Stores a message for HH:MM today, in this machine's local time.
    /// At that time hub next holds it for each session and sends it as
    /// it sends other held messages. --all means every live worker at
    /// that time, a session on a card or that has reported. A time
    /// already past exits 2. Delete the stored file to cancel it.
    #[command(after_help = "Example: hub at 20:00 --all \\\n  --file /tmp/resume.md")]
    At(messages::at::AtArgs),
    /// Print and archive a report
    ///
    /// Prints a worker's report and archives it, so it no longer counts
    /// as unread. Then it lists the other unread reports. Run it when
    /// hub next prints a report line. --note also adds a line to
    /// notes.md, and --card adds that line to the card's Log.
    #[command(after_help = "Example: hub read docs-fix \\\n  --note \"merged #9\"")]
    Read(messages::read::ReadArgs),
    /// Write your report (workers)
    ///
    /// A worker runs it to give its report to the hub. It writes
    /// report-NAME.md in the run folder in one step, so the hub never
    /// reads half of it. NAME is your agent name, which hub asks Herdr
    /// for. FILE or standard input gives the text, and hub next tells
    /// the hub. Empty text writes nothing.
    ///
    /// A report may start with a header, YAML between two --- lines,
    /// that gives its status, summary, checks and review. A header that
    /// fails its checks is refused with the field's name, and nothing
    /// is written. In a linked worktree, hub also records the changed
    /// files and the tree hash that git gives.
    #[command(after_help = "Example: hub report /tmp/report.md")]
    Report(messages::report::ReportArgs),
    /// Print held messages (workers)
    ///
    /// Prints every message the hub holds for you and counts each as
    /// delivered, so hub next never sends it. A worker runs it before
    /// it writes its handoff.
    #[command(after_help = "Example: hub inbox docs-fix")]
    Inbox(messages::inbox::InboxArgs),
    /// Wake me after a job (workers)
    ///
    /// A worker runs it before it ends its turn to wait on a long job.
    /// hub watch prods the worker once PID ends, FILE changes or the
    /// deadline passes. It returns at once. A new wait replaces the
    /// old one.
    #[command(after_help = "Example: hub wait docs-fix \\\n  --pid 4242 --deadline 30")]
    Wait(watch::wait::WaitArgs),
    /// Add a timed line to notes.md
    ///
    /// Adds TEXT to the run's notes.md as a line that starts with the
    /// local time. The first line of each day gets a date heading. A
    /// hub runs it to log what happened, such as a merge.
    #[command(after_help = "Example: hub note \"merged #9\"")]
    Note(messages::note::NoteArgs),
    /// What waits on the user
    ///
    /// Prints the board line, reviews.md and each open question
    /// in full, so the user can answer without asking what a question
    /// was. Run it when the user asks what waits on them.
    #[command(after_help = "Example: hub brief")]
    Brief(decisions::brief::BriefArgs),
    /// Open questions, Q1 to Q9
    ///
    /// Prints every open question on todo, active, in-review and blocked
    /// cards in full, each with a question number Q1 to Q9 that every
    /// hub on this PC shares. A number stays with its question until no
    /// numbered question waits; past Q9, a Held line counts the rest.
    /// The first line counts everything that waits on the user, and
    /// one line each names a hub fault, a pending approval, a session
    /// that waits in its tab, a stalled card and a pull request to
    /// review. The hub's sidebar row shows the same count. The hub
    /// ends every message to the user with this output.
    #[command(after_help = "Example: hub waiting")]
    Waiting(decisions::waiting::WaitingArgs),
    /// List or change the rules
    ///
    /// Alone, prints each live rule whose end has not come with its
    /// number, then the rules the user has not approved, after the
    /// others, under Unapproved, then a count of the live rules.
    /// add, change, end and import with no RUN ask the user first.
    /// A rule ends at the tag at its end, as below. A rule with no
    /// tag, or whose end cannot be checked, stays.
    #[command(after_help = "Example: hub rules end 2

End tags, a date the rule holds through,
a merge, a done card, or never
(until: 2026-11-25)
(until: pr owner/name#39 merged)
(until: card DEMO-KB-007 done)
(until: never)")]
    Rules(decisions::rules::RulesArgs),
    /// Check or write a rule change
    ///
    /// The adapter that request, pdev's approval program, starts for a
    /// change to rules.md. hub rules add, change, end and import file
    /// such a change, so no person or agent types this command. With
    /// prepare, it checks the change, which arrives as JSON on
    /// standard input, and builds the card the user reads. With run,
    /// it writes the change after the user's yes. The registry file
    /// hub-rules.json in
    /// ~/.config/pde/approval-adapters.d/ names hub as the adapter.
    #[command(after_help = "Example: hub approval prepare \\\n  < call.json")]
    Approval(decisions::approval::ApprovalArgs),
    /// Put a question on a card
    ///
    /// Adds the question in FILE to the card's Open Questions, where
    /// card gives it a Q number and date, so hub waiting, hub brief and
    /// hub board show it. FILE starts with a ## title, then the
    /// question, two or more choices that each start with -, a
    /// Recommended line and an If no reply line. It refuses a card that
    /// is not todo, active, in-review or blocked. While the user is
    /// away, the item is a pick when the Recommended line starts with
    /// a choice's label, followed by a comma, period, colon, ) or
    /// nothing, so only hub picks lists it. With --pick it is a pick
    /// while the user is here too, and with --wait it waits. With
    /// --session NAME FILE, for a question no card can hold, it saves
    /// the question for that session and prints its wait ID, such as
    /// sq:7.
    #[command(after_help = "Example: hub ask DEMO-KB-007 question.md")]
    Ask(decisions::ask::AskArgs),
    /// Save the user's answer
    ///
    /// With Q2 ANSWER, records the reply to question number Q2 and prints
    /// the question's title and the answer. With P2 ANSWER, does the
    /// same for pick number P2 and says whether the answer is the pick.
    /// With KEY Q3 ANSWER, moves the card's own question Q3 to its
    /// Decisions. With --wait ID ANSWER, logs the answer to a
    /// session question and ends its wait. With --wait ID --drop
    /// REASON, ends it with no answer. Run it when the user answers.
    #[command(after_help = "Example: hub answer Q2 \"A\"")]
    Answer(decisions::answer::AnswerArgs),
    /// List, add and change picks
    ///
    /// A pick is an Open Questions item with a Pick line under its title,
    /// which names one choice. The work goes on with that choice, and the
    /// item stays on the card until hub answer records the user's reply.
    /// hub picks alone lists the picks as P1 to P9. A held pick, one with
    /// a Held line too, waits on the user, so hub waiting lists it with
    /// the questions.
    #[command(after_help = "Example: hub picks")]
    Picks(decisions::picks::PicksArgs),
    /// Save that the user is away
    ///
    /// Saves the away state for every hub on this machine and prints
    /// the time it started. While away, hub ask files a question as a
    /// pick, so the work goes on with the recommended choice. It then
    /// lists each open question that can become a pick with hub picks
    /// add. Run it only when the user says they are away.
    #[command(after_help = "Example: hub away")]
    Away(presence::away::AwayArgs),
    /// Save that the user is back
    ///
    /// Saves that the user is here and prints the picks that went ahead
    /// without the user, as hub picks does. Run it only when the user
    /// says they are back.
    #[command(after_help = "Example: hub back")]
    Back(presence::back::BackArgs),
    /// Print what the user typed
    ///
    /// Prints each message the user typed in any top-level OpenCode or
    /// Pi session on this machine since TIME, oldest first, with its
    /// time and session ID, which is a file path for Pi. Subagent
    /// sessions, hub and watch messages and each session's first prompt
    /// are left out. A hub runs it before it lists a question as
    /// waiting, since the user may have answered in another chat.
    #[command(after_help = "Example: hub typed --since 2026-12-16")]
    Typed(history::typed::TypedArgs),
    /// Count last week's messages
    ///
    /// Prints the median messages a day, share of half-hours with a
    /// message and longest gap over last week's days with 20 or more of
    /// the messages `hub typed` prints. Each number has its baseline
    /// beside it when ~/.config/hub/week-baselines sets one. A timer
    /// runs `hub week --send` on Mondays at 09:00.
    #[command(after_help = "Example: hub week --send")]
    Week(history::week::WeekArgs),
    /// Print a session as JSON
    ///
    /// Prints one line of JSON with a session's messages, model steps,
    /// tool calls and subagents, from any program hub reads. Without
    /// --session it reads the session it runs in. session-review's
    /// scripts read it.
    #[command(after_help = "Example: hub transcript")]
    Transcript(history::transcript::TranscriptArgs),
    /// Print a day's model steps
    ///
    /// Prints one line of JSON for each model step saved on DATE, a
    /// local day, in every OpenCode and Pi session on this machine,
    /// oldest first. session-review's day review reads it.
    #[command(after_help = "Example: hub usage --date 2026-12-16")]
    Usage(history::usage::UsageArgs),
    /// Start the next hub
    ///
    /// Starts the next hub in a new tab, in OpenCode or regent, on the
    /// model rules.md names for it, and gives it the handoff file. Then
    /// it checks the reasoning effort of its first reply. Run it when
    /// hub next or hub status says hand off now.
    #[command(
        after_help = "Example: hub handoff kanban-hub-14 \\\n  /tmp/hub-14.md --harness regent"
    )]
    Handoff(sessions::handoff::HandoffArgs),
    /// Put a worker on a todo card
    ///
    /// Writes the card's handoff from its Context, criteria and
    /// Decisions, picks the model, moves the card to active and starts
    /// its worker, as hub launch does. It refuses a card that is not
    /// todo, has no criteria, waits on another card, or whose project
    /// has no row in hub-projects.toml. Run it to start a todo card.
    #[command(after_help = "Example: hub start DEMO-KB-007 --dry-run")]
    Start(sessions::start::StartArgs),
    /// Start a worker from a handoff
    ///
    /// Starts a worker in a new tab or workspace, gives it the handoff
    /// file, and records the start on its card and in notes.md. A card
    /// key at the start of NAME makes it that card's worker, and a
    /// todo card moves to active first. Run it to start a worker from
    /// a handoff that is already written. A worker passes --successor
    /// to start its own next session.
    #[command(
        after_help = "Example: hub launch demo-kb-007-impl \\\n  /tmp/impl.md \\\n  --model anthropic/claude-sonnet-5#high"
    )]
    Launch(sessions::launch::LaunchArgs),
    /// Take on an old hub or worker
    ///
    /// Run it when hub next prints no hub handoff for NAME, or when an
    /// auto run is over. NAME is an older hub of this run that no hub
    /// handoff named, or an auto hub such as auto-hub-2. It writes the
    /// handoff for NAME's session review, so hub clean closes NAME once
    /// it is idle. When NAME is a worker that hub launch did not
    /// start, hub watch watches it from now on.
    #[command(after_help = "Example: hub adopt kanban-hub-3")]
    Adopt(sessions::adopt::AdoptArgs),
    /// Close and park finished tabs
    ///
    /// Closes the tab of each to-close session and parks each to-park
    /// one, the states hub status shows. Kept sessions stay. Only tabs
    /// with this run's sessions change, the ones hub launch started from
    /// it, that reported to it, or that it handed off from. A to-close
    /// session of another run closes with such a tab. One exception is
    /// an auto hub it adopted. Once that hub is to-close, every tab in
    /// its workspace and in the workspaces of the sessions its run
    /// started can close too. A workspace where this hub or another open
    /// hub runs keeps its tabs, and so does the desk. Herdr closes each
    /// workspace with its last tab. Run it after hub next names to-close
    /// or to-park sessions. Each kept line says what kept the tab. A
    /// session kept while the user is in its pane is named by hub next
    /// again once the user leaves.
    /// --dry-run shows what it would do.
    /// --open-runs cleans each run whose hub is open, as the clean job does.
    #[command(after_help = "Example: hub clean --dry-run")]
    Clean(sessions::clean::CleanArgs),
    /// Close one tab, keep its ID
    ///
    /// Parks one to-park session now, rather than waiting for hub
    /// clean. It saves the session's ID, adds it to its card and closes
    /// its tab. A later hub send reopens it. A session in another state
    /// stays, and the reason prints.
    #[command(after_help = "Example: hub park docs-fix")]
    Park(sessions::park::ParkArgs),
    /// Close one worker's tab now
    ///
    /// Saves the worker's session on its card, then closes its tab. A
    /// worker in its turn stays unless --force is given. A hub stays,
    /// and so does a tab that holds other work.
    #[command(after_help = "Example: hub stop docs-fix")]
    Stop(sessions::stop::StopArgs),
    /// The steps of an auto run
    ///
    /// An auto run works a list of cards the user approved, without the
    /// user, until each stops at a pull request or a question. Run its
    /// steps in the order todo, check, approve, now. Each step needs
    /// --run DIR, the auto run's folder. In a hub's pane, $HUB_RUN is
    /// that hub's own folder.
    #[command(after_help = "Example: hub auto check --run /tmp/run2")]
    Auto(auto::auto::AutoArgs),
    /// Mark a pane "needs you"
    ///
    /// Saves why the session waits on the user, so hub waiting
    /// prints it in any hub, and shows "needs you" in the sidebar
    /// in place of the session's state. Run it when a session waits
    /// for something no card holds. It refuses without --why. A
    /// second flag replaces the reason. The wait and its mark stay
    /// until hub unflag ends the wait, also after the session works
    /// again. With --machine it needs a name and only sets the mark.
    #[command(after_help = "Example: hub flag docs-fix \\\n  --why \"review the plan\"")]
    Flag(layout::flag::FlagArgs),
    /// Clear the "needs you" mark
    ///
    /// Ends the wait that hub flag saved, logs the reason, and
    /// removes the mark. Run it when you send the session the
    /// user's answer. It refuses without --why, and ends no
    /// question. It works for a session that is gone. With
    /// --machine it only removes the mark.
    #[command(after_help = "Example: hub unflag docs-fix \\\n  --why \"answered\"")]
    Unflag(layout::unflag::UnflagArgs),
    /// Is an OpenCode session alive
    ///
    /// Reads this machine's OpenCode database and prints the message
    /// count, the newest time, the last tool, and working, finished or
    /// stopped. It sees subagents that Herdr does not list. Run it
    /// before you call a session dead.
    #[command(after_help = "Example: hub alive ses_0a1b2c3d4e5f")]
    Alive(sessions::alive::AliveArgs),
    /// Approval requests and state
    ///
    /// Reads the approval request files and prints each live
    /// session's requests from the last day, and every open request,
    /// with its state, one of pending, approved, running, declined, ran,
    /// interrupted, expired, needs a newer hub or unknown version. Only
    /// pending waits on the user. Run it before you tell the user an
    /// approval waits.
    #[command(after_help = "Example: hub requests --json")]
    Requests(decisions::requests::RequestsArgs),
    /// Show a tab or the next hub
    ///
    /// With a name, shows that session's tab. With none, shows the hub
    /// after the one you look at, in sidebar order, wrapping to the
    /// first. A hub is an agent whose name ends in -hub-N. In Herdr,
    /// the prefix key then shift+h runs `hub go`.
    #[command(after_help = "Example: hub go docs-fix")]
    Go(layout::go::GoArgs),
    /// Put hubs at the sidebar top
    ///
    /// Moves every hub's workspace on this machine to the top of the
    /// sidebar. Hubs named kanban-hub-N come first, then the desk, then
    /// the other hubs. It also cuts the agent list to the front hubs,
    /// the agents on the desk and the sessions that wait on the user.
    /// A hub runs it when it starts.
    #[command(after_help = "Example: hub gather")]
    Gather(layout::gather::GatherArgs),
    /// Make the user's desk
    ///
    /// Makes the desk workspace when it is missing, with hub board in
    /// its first tab and a shell in its second. Then it moves the desk
    /// below the hubs named kanban-hub-N, as hub gather does. Run it to
    /// set up the workspace you watch from a phone. Its steps put an
    /// agent on the desk, take it off, or set its place.
    #[command(after_help = "Example: hub desk")]
    Desk(layout::desk::DeskArgs),
    /// Put back hubs and desk
    ///
    /// Sets the agent list again on this machine. It shows the front
    /// hub, then the agents on the desk in tab order, then the sessions
    /// that wait on the user. It moves no workspace. The pde.hub Herdr
    /// plugin runs it when Herdr starts, when it detects an agent and
    /// when a pane or tab moves, and hub watch runs it every 5
    /// seconds.
    #[command(after_help = "Example: hub restore")]
    Restore(layout::restore::RestoreArgs),
    /// Cards, sessions and gauges
    ///
    /// --print, --dump and --control each draw
    /// a new board, not the one that listens.
    /// --json prints one read for the Pi hub.
    // The parent Cli sets max_term_width, and clap does not re-wrap this
    // subcommand's help by a subcommand-level one, so use term_width: its
    // built-in -h line otherwise reaches 40 columns.
    #[command(term_width = 39)]
    #[command(after_help = "Example: hub board --listen")]
    Board(board::board::BoardArgs),
}

impl Command {
    /// Returns the name the user typed, such as `go`.
    pub fn name(&self) -> &'static str {
        match self {
            Command::Status { .. } => "status",
            Command::Next { .. } => "next",
            Command::Watch { .. } => "watch",
            Command::Send { .. } => "send",
            Command::At { .. } => "at",
            Command::Read { .. } => "read",
            Command::Report { .. } => "report",
            Command::Inbox { .. } => "inbox",
            Command::Wait { .. } => "wait",
            Command::Note { .. } => "note",
            Command::Brief { .. } => "brief",
            Command::Waiting { .. } => "waiting",
            Command::Rules { .. } => "rules",
            Command::Approval { .. } => "approval",
            Command::Ask { .. } => "ask",
            Command::Answer { .. } => "answer",
            Command::Picks { .. } => "picks",
            Command::Away { .. } => "away",
            Command::Back { .. } => "back",
            Command::Typed { .. } => "typed",
            Command::Week { .. } => "week",
            Command::Transcript { .. } => "transcript",
            Command::Usage { .. } => "usage",
            Command::Handoff { .. } => "handoff",
            Command::Start { .. } => "start",
            Command::Launch { .. } => "launch",
            Command::Adopt { .. } => "adopt",
            Command::Clean { .. } => "clean",
            Command::Park { .. } => "park",
            Command::Stop { .. } => "stop",
            Command::Auto { .. } => "auto",
            Command::Flag { .. } => "flag",
            Command::Unflag { .. } => "unflag",
            Command::Alive { .. } => "alive",
            Command::Requests { .. } => "requests",
            Command::Go { .. } => "go",
            Command::Gather { .. } => "gather",
            Command::Desk { .. } => "desk",
            Command::Restore { .. } => "restore",
            Command::Board { .. } => "board",
        }
    }
}

/// Parses the arguments after `hub`. clap prints its own message and
/// exits for help, the version and bad flags.
///
/// # Errors
///
/// `HubError::Usage` for a bad agent name or card key, with the
/// message its parser gave, such as `Docs/Fix is not an agent name`.
pub fn parse_command() -> Result<Cli, HubError> {
    Cli::try_parse().map_err(|error| match error.kind() {
        // clap keeps the `from_str` error as the source.
        ErrorKind::ValueValidation => HubError::Usage(
            error
                .source()
                .map_or_else(|| error.to_string(), ToString::to_string),
        ),
        _ => error.exit(),
    })
}

/// Reads a question's Q number, given as `3`, `Q3` or `q3`.
pub(crate) fn parse_question_number(text: &str) -> Result<u32, String> {
    let digits = text.strip_prefix(['Q', 'q']).unwrap_or(text);
    match digits.parse::<u32>() {
        Ok(number) if number > 0 => Ok(number),
        _ => Err(format!("'{text}' is not a Q number, such as Q3 or 3")),
    }
}

/// Tells whether a command works with `--machine`, which only
/// `status`, `send`, `flag` and `unflag` do. The rest read this
/// machine's files and database, or its own Herdr sidebar.
pub fn can_take_machine(command: &Command) -> bool {
    match command {
        Command::Status { .. }
        | Command::Send { .. }
        | Command::Flag { .. }
        | Command::Unflag { .. } => true,
        Command::Next { .. }
        | Command::Watch { .. }
        | Command::Wait { .. }
        | Command::At { .. }
        | Command::Read { .. }
        | Command::Report { .. }
        | Command::Inbox { .. }
        | Command::Note { .. }
        | Command::Brief { .. }
        | Command::Waiting { .. }
        | Command::Rules { .. }
        | Command::Approval { .. }
        | Command::Ask { .. }
        | Command::Answer { .. }
        | Command::Picks { .. }
        | Command::Away { .. }
        | Command::Back { .. }
        | Command::Typed { .. }
        | Command::Week { .. }
        | Command::Transcript { .. }
        | Command::Usage { .. }
        | Command::Handoff { .. }
        | Command::Start { .. }
        | Command::Launch { .. }
        | Command::Adopt { .. }
        | Command::Clean { .. }
        | Command::Park { .. }
        | Command::Stop { .. }
        | Command::Auto { .. }
        | Command::Alive { .. }
        | Command::Requests { .. }
        | Command::Go { .. }
        | Command::Gather { .. }
        | Command::Desk { .. }
        | Command::Restore { .. }
        | Command::Board { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;
    use crate::shared::AgentName;

    /// Adds each visible command under `command` to `commands` with its
    /// path, such as `hub watch job`.
    fn list_visible_commands<'a>(
        command: &'a clap::Command,
        path: &str,
        commands: &mut Vec<(String, &'a clap::Command)>,
    ) {
        for subcommand in command.get_subcommands() {
            if subcommand.is_hide_set() {
                continue;
            }
            let subcommand_path = format!("{path} {}", subcommand.get_name());
            commands.push((subcommand_path.clone(), subcommand));
            list_visible_commands(subcommand, &subcommand_path, commands);
        }
    }

    /// Each visible command, at any depth, needs a paragraph for its
    /// `--help` and an example of itself. Without them the user guesses
    /// from a one-line summary. An example copied from another command
    /// would show the wrong usage. `hub rules prune` has only its
    /// summary and is the one command left out.
    #[test]
    fn command_help_has_long_text_and_example() {
        let hub = Cli::command();
        let mut commands = Vec::new();
        list_visible_commands(&hub, "hub", &mut commands);
        commands.retain(|(path, _)| path != "hub rules prune");

        for (path, command) in commands {
            let example = command
                .get_after_help()
                .map(ToString::to_string)
                .unwrap_or_default();
            assert!(
                command.get_long_about().is_some(),
                "{path} has no long help"
            );
            assert!(
                example.starts_with(&format!("Example: {path}")),
                "{path} has the example {example:?}"
            );
        }
    }

    /// Help is read on a 40-column phone, where a longer line wraps
    /// mid-word. clap wraps the text to 40 columns but splits a long
    /// example at any space, so examples must wrap by hand with a
    /// shell `\`. clap never wraps the usage line, so it is left out.
    #[test]
    fn command_help_fits_phone_width() {
        let mut hub = Cli::command();
        hub.build();
        let mut pages = vec![("hub".to_owned(), hub.render_long_help().to_string())];
        for command in hub.get_subcommands_mut() {
            let path = format!("hub {}", command.get_name());
            pages.push((path.clone(), format_help_and_example(command)));
            for step in command.get_subcommands_mut() {
                let step_path = format!("{path} {}", step.get_name());
                pages.push((step_path, format_help_and_example(step)));
            }
        }

        for (path, page) in pages {
            for line in page.lines().filter(|line| !line.starts_with("Usage:")) {
                assert!(line.chars().count() <= 40, "{path}: {line:?}");
            }
        }
    }

    /// One command's long help, then its example as written in the source.
    fn format_help_and_example(command: &mut clap::Command) -> String {
        let example = command
            .get_after_help()
            .map(ToString::to_string)
            .unwrap_or_default();
        format!("{}\n{example}", command.render_long_help())
    }

    /// `hub --help` prints a command list written by hand, which once
    /// kept `board` as "check the mouse in a pane" long after it became
    /// the phone board. Each visible command's line must match the first
    /// line of that command's help, and carry `*` exactly when the command
    /// takes `--run`.
    #[test]
    fn hub_help_list_matches_each_command() {
        let expected: Vec<(String, String)> = Cli::command()
            .get_subcommands()
            .filter(|command| !command.is_hide_set())
            .map(|command| {
                let takes_run = command.get_arguments().any(|arg| arg.get_id() == "run");
                let mark = if takes_run { "*" } else { "" };
                let about = command.get_about().map(ToString::to_string);
                (
                    format!("{}{mark}", command.get_name()),
                    about.unwrap_or_default(),
                )
            })
            .collect();

        let help = Cli::command().render_help().to_string();
        let listed: Vec<(String, String)> = help
            .lines()
            .filter_map(|line| line.strip_prefix("  ")?.split_once(' '))
            .map(|(name, about)| (name.to_owned(), about.trim_start().to_owned()))
            .collect();

        assert_eq!(listed, expected);
    }

    /// `hub watch --help` lists `run` and `job`. A user tries a job by
    /// hand with `hub watch job`, and help is where they find it.
    #[test]
    fn hub_help_lists_watch_run_and_job() {
        let hub = Cli::command();
        let watch = hub.find_subcommand("watch").unwrap();
        let shown: Vec<&str> = watch
            .get_subcommands()
            .filter(|step| !step.is_hide_set())
            .map(clap::Command::get_name)
            .collect();

        assert!(shown.contains(&"run"), "{shown:?}");
        assert!(shown.contains(&"job"), "{shown:?}");
    }

    /// A remote hub lists, flags and messages sessions on another
    /// machine with `--machine`, so refusing it there leaves those
    /// sessions unseen, unmarked or without their message. Allowing it
    /// on `go` would make `go` jump, in this machine's sidebar, to a hub
    /// found on another machine, and on `alive` would read this
    /// machine's database for another machine's session. `clean` and
    /// `park` check this machine's worktrees with git. With `--machine`,
    /// they would read this machine's git facts but close tabs on
    /// another machine.
    #[test]
    fn takes_machine_refuses_local_only_commands() {
        let name: AgentName = "docs-fix".parse().unwrap();
        let cases = [
            (
                "status",
                Command::Status(sessions::status::StatusArgs {
                    run: RunArg { run: None },
                    json: false,
                }),
                true,
            ),
            (
                "send",
                Command::Send(messages::send::SendArgs {
                    run: RunArg { run: None },
                    name: name.clone(),
                    message: Some("Rebase on main.".to_owned()),
                    file: None,
                }),
                true,
            ),
            (
                "flag",
                Command::Flag(layout::flag::FlagArgs {
                    name: Some(name.clone()),
                    why: None,
                }),
                true,
            ),
            (
                "unflag",
                Command::Unflag(layout::unflag::UnflagArgs {
                    name: name.clone(),
                    why: None,
                }),
                true,
            ),
            (
                "alive",
                Command::Alive(sessions::alive::AliveArgs {
                    session: "ses_0a1b2c3d4e5f".to_owned(),
                }),
                false,
            ),
            (
                "clean",
                Command::Clean(sessions::clean::CleanArgs {
                    run: RunArg { run: None },
                    dry_run: false,
                    open_runs: false,
                }),
                false,
            ),
            (
                "park",
                Command::Park(sessions::park::ParkArgs {
                    run: RunArg { run: None },
                    name: name.clone(),
                }),
                false,
            ),
            ("go", Command::Go(layout::go::GoArgs { name: None }), false),
            (
                "gather",
                Command::Gather(layout::gather::GatherArgs {}),
                false,
            ),
            (
                "desk",
                Command::Desk(layout::desk::DeskArgs { step: None }),
                false,
            ),
        ];

        for (case_name, command, expected) in cases {
            assert_eq!(can_take_machine(&command), expected, "{case_name}");
        }
    }
}
