//! Reads the command line into a `Command`. Read `parse_command`
//! first.

use std::error::Error as _;
use std::path::{Path, PathBuf};

use clap::error::ErrorKind;
use clap::{ArgGroup, Parser};
use jiff::civil::{Date, DateTime, Time};

use super::ask::{WaitReason, WaitReply};
use super::handoff::Harness;
use super::rules::AdapterStep;
use super::start::Role;
use crate::board::ScreenSize;
use crate::external::cards::CardKey;
use crate::external::programs::ProgramName;
use crate::shared::{AgentName, HubError};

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
  restore-sidebar Put back hubs and desk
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
    Status {
        #[command(flatten)]
        run: RunArg,
        /// Print the same facts as JSON
        #[arg(long)]
        json: bool,
    },
    /// Wait for news, print one line
    ///
    /// Waits until something needs the hub, such as a new report, a
    /// blocked session or a finished one. Then it prints one line and
    /// exits. A hub keeps one running in the background and starts it
    /// again after each line. A newer one makes an older one exit.
    #[command(after_help = "Example: hub next --timeout 600")]
    Next {
        #[command(flatten)]
        run: RunArg,
        /// Give up after this many seconds
        #[arg(long, value_name = "SECONDS")]
        timeout: Option<f64>,
        /// Print the news as JSON
        #[arg(long)]
        json: bool,
        /// Start old hubs' session reviews, which are off by default
        #[arg(long)]
        start_reviews: bool,
    },
    /// Catch stalled workers
    ///
    /// One watch per machine prods a worker idle 10 minutes that owes a
    /// report and marks a blocked worker "needs you". A report that
    /// waits 10 minutes reaches the next hub next as missed report, or
    /// the phone when the hub is gone. A hub runs hub watch start once.
    /// hub report restarts a dead watch.
    #[command(after_help = "Example: hub watch start")]
    Watch {
        #[command(subcommand)]
        step: WatchStep,
    },
    /// Deliver, or hold until free
    ///
    /// Sends a message to a session at once when it can take it.
    /// Otherwise the hub holds it, and hub next sends it later, oldest
    /// first. A parked session first reopens in a new tab. Use it for
    /// every message to a session, and --file for long text. It works
    /// with --machine.
    #[command(after_help = "Example: hub send docs-fix \\\n  --file /tmp/msg.md")]
    Send {
        #[command(flatten)]
        run: RunArg,
        /// The session's agent name
        name: AgentName,
        /// The message text
        #[arg(required_unless_present = "file", conflicts_with = "file")]
        message: Option<String>,
        /// Read the message from this file
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
    },
    /// Send a message later today
    ///
    /// Stores a message for HH:MM today, in this machine's local time.
    /// At that time hub next holds it for each session and sends it as
    /// it sends other held messages. --all means every live worker at
    /// that time, a session on a card or that has reported. A time
    /// already past exits 2. Delete the stored file to cancel it.
    #[command(after_help = "Example: hub at 20:00 --all \\\n  --file /tmp/resume.md")]
    At {
        #[command(flatten)]
        run: RunArg,
        /// The time today, such as 20:00
        #[arg(value_name = "HH:MM")]
        time: jiff::civil::Time,
        /// The sessions' agent names
        #[arg(
            long,
            num_args = 1..,
            required_unless_present = "all",
            conflicts_with = "all",
            value_name = "NAME"
        )]
        to: Vec<AgentName>,
        /// Every live worker, at that time
        #[arg(long)]
        all: bool,
        /// Read the message from this file
        #[arg(long, value_name = "PATH")]
        file: PathBuf,
    },
    /// Print and archive a report
    ///
    /// Prints a worker's report and archives it, so it no longer counts
    /// as unread. Then it lists the other unread reports. Run it when
    /// hub next prints a report line. --note also adds a line to
    /// notes.md, and --card adds that line to the card's Log.
    #[command(after_help = "Example: hub read docs-fix \\\n  --note \"merged #9\"")]
    Read {
        #[command(flatten)]
        run: RunArg,
        /// The session's agent name
        name: AgentName,
        /// Add this line to notes.md
        #[arg(long)]
        note: Option<String>,
        /// Also add the note to the card, from the name or this key
        // `None` without `--card`, `Some(None)` for `--card` alone.
        #[arg(long, value_name = "KEY", requires = "note")]
        card: Option<Option<CardKey>>,
    },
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
    Report {
        #[command(flatten)]
        run: RunArg,
        /// Do not read the header, so a bad header is saved as plain text
        /// and no status is recorded
        #[arg(long)]
        raw: bool,
        /// The report file, or - for standard input
        // `None` reads standard input too.
        file: Option<PathBuf>,
    },
    /// Print held messages (workers)
    ///
    /// Prints every message the hub holds for you and counts each as
    /// delivered, so hub next never sends it. A worker runs it before
    /// it writes its handoff.
    #[command(after_help = "Example: hub inbox docs-fix")]
    Inbox {
        #[command(flatten)]
        run: RunArg,
        /// Your agent name
        name: AgentName,
    },
    /// Wake me after a job (workers)
    ///
    /// A worker runs it before it ends its turn to wait on a long job.
    /// hub watch prods the worker once PID ends, FILE changes or the
    /// deadline passes. It returns at once. A new wait replaces the
    /// old one.
    #[command(after_help = "Example: hub wait docs-fix \\\n  --pid 4242 --deadline 30")]
    Wait {
        #[command(flatten)]
        run: RunArg,
        /// Your agent name
        name: AgentName,
        /// The job's process ID
        #[arg(long, required_unless_present = "file", conflicts_with = "file")]
        pid: Option<u32>,
        /// A file the job writes when it ends
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// Prod me after this many minutes anyway
        #[arg(long, value_name = "MINUTES", value_parser = clap::value_parser!(u32).range(1..))]
        deadline: u32,
    },
    /// Add a timed line to notes.md
    ///
    /// Adds TEXT to the run's notes.md as a line that starts with the
    /// local time. The first line of each day gets a date heading. A
    /// hub runs it to log what happened, such as a merge.
    #[command(after_help = "Example: hub note \"merged #9\"")]
    Note {
        #[command(flatten)]
        run: RunArg,
        /// The line to add
        text: String,
    },
    /// What waits on the user
    ///
    /// Prints the board line, reviews.md and each open question
    /// in full, so the user can answer without asking what a question
    /// was. Run it when the user asks what waits on them.
    #[command(after_help = "Example: hub brief")]
    Brief {
        #[command(flatten)]
        run: RunArg,
    },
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
    Waiting {
        #[command(flatten)]
        run: RunArg,
        /// Label only the hub's sidebar row, with N and, while the user is
        /// away, the word "away". regent runs it after each board read.
        #[arg(long, value_name = "N")]
        set_count: Option<usize>,
        /// Print the count and the wait list as one line of JSON
        #[arg(long, conflicts_with = "set_count")]
        json: bool,
    },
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
    Rules {
        /// The hub's run folder
        #[arg(long, value_name = "DIR", global = true)]
        run: Option<PathBuf>,
        #[command(subcommand)]
        command: Option<RulesCommand>,
    },
    // `request`, pdev's approval program, runs this command once to
    // check a proposed change to `rules.md`, and again to write it after the
    // user approves. A person never types it, so help hides it.
    #[command(hide = true)]
    Approval { step: AdapterStep },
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
    Ask {
        /// KEY FILE, or FILE with --session
        #[arg(num_args = 1..=2, required = true, value_name = "VALUES")]
        values: Vec<String>,
        /// The session that asks a question
        /// no card can hold
        #[arg(long, value_name = "NAME", conflicts_with = "pick")]
        session: Option<AgentName>,
        /// Go on with the recommended choice until the user answers. While
        /// the user is here, it works only for a card on a live auto run's list
        #[arg(long, conflicts_with = "wait")]
        pick: bool,
        /// Wait for the user even while they are away. REASON names what
        /// the question asks about and is kept on the card, so the
        /// question never becomes a pick
        #[arg(long, value_name = "REASON")]
        wait: Option<WaitReason>,
    },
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
    Answer {
        /// Q2 ANSWER, P2 ANSWER, KEY Q3 ANSWER,
        /// or ANSWER with --wait
        #[arg(num_args = 1..=3, value_name = "VALUES")]
        values: Vec<String>,
        /// A session question's wait ID,
        /// such as sq:7
        #[arg(long, value_name = "ID")]
        wait: Option<String>,
        /// End the --wait question with no
        /// answer, for this reason
        #[arg(long, value_name = "REASON", requires = "wait")]
        drop: Option<String>,
    },
    /// List, add and change picks
    ///
    /// A pick is an Open Questions item with a Pick line under its title,
    /// which names one choice. The work goes on with that choice, and the
    /// item stays on the card until hub answer records the user's reply.
    /// hub picks alone lists the picks as P1 to P9. A held pick, one with
    /// a Held line too, waits on the user, so hub waiting lists it with
    /// the questions.
    #[command(after_help = "Example: hub picks")]
    Picks {
        #[command(subcommand)]
        action: Option<PicksAction>,
    },
    /// Save that the user is away
    ///
    /// Saves the away state for every hub on this machine and prints
    /// the time it started. While away, hub ask files a question as a
    /// pick, so the work goes on with the recommended choice. It then
    /// lists each open question that can become a pick with hub picks
    /// add. Run it only when the user says they are away.
    #[command(after_help = "Example: hub away")]
    Away,
    /// Save that the user is back
    ///
    /// Saves that the user is here and prints the picks that went ahead
    /// without the user, as hub picks does. Run it only when the user
    /// says they are back.
    #[command(after_help = "Example: hub back")]
    Back,
    /// Print what the user typed
    ///
    /// Prints each message the user typed in any top-level OpenCode or
    /// Pi session on this machine since TIME, oldest first, with its
    /// time and session ID, which is a file path for Pi. Subagent
    /// sessions, hub and watch messages and each session's first prompt
    /// are left out. A hub runs it before it lists a question as
    /// waiting, since the user may have answered in another chat.
    #[command(after_help = "Example: hub typed --since 2026-12-16")]
    Typed {
        /// A local date, which means its midnight, or a local date and
        /// time, such as 2026-12-16T09:00
        #[arg(long, value_name = "TIME", value_parser = parse_since)]
        since: DateTime,
    },
    /// Count last week's messages
    ///
    /// Prints the median messages a day, share of half-hours with a
    /// message and longest gap over last week's days with 20 or more of
    /// the messages `hub typed` prints. Each number has its baseline
    /// beside it when ~/.config/hub/week-baselines sets one. A timer
    /// runs `hub week --send` on Mondays at 09:00.
    #[command(after_help = "Example: hub week --send")]
    Week {
        /// Also send the lines to the phone with moshi-hook
        #[arg(long)]
        send: bool,
    },
    /// Print a session as JSON
    ///
    /// Prints one line of JSON with a session's messages, model steps,
    /// tool calls and subagents, from any program hub reads. Without
    /// --session it reads the session it runs in. session-review's
    /// scripts read it.
    #[command(after_help = "Example: hub transcript")]
    Transcript {
        /// A session ID, such as an OpenCode ID or the path of a Pi
        /// session file
        #[arg(long, value_name = "ID")]
        session: Option<String>,
        /// The session's program, such as pi, when its ID's shape
        /// cannot tell it
        #[arg(long, value_name = "NAME", requires = "session", value_parser = parse_program)]
        program: Option<ProgramName>,
    },
    /// Print a day's model steps
    ///
    /// Prints one line of JSON for each model step saved on DATE, a
    /// local day, in every OpenCode and Pi session on this machine,
    /// oldest first. session-review's day review reads it.
    #[command(after_help = "Example: hub usage --date 2026-12-16")]
    Usage {
        /// A local date, such as 2026-12-16
        #[arg(long, value_name = "DATE", value_parser = parse_date)]
        date: Date,
    },
    /// Start the next hub
    ///
    /// Starts the next hub in a new tab, in OpenCode or regent, on the
    /// model rules.md names for it, and gives it the handoff file. Then
    /// it checks the reasoning effort of its first reply. Run it when
    /// hub next or hub status says hand off now.
    #[command(
        after_help = "Example: hub handoff kanban-hub-14 \\\n  /tmp/hub-14.md --harness regent"
    )]
    Handoff {
        #[command(flatten)]
        run: RunArg,
        /// The next hub's agent name
        name: AgentName,
        /// The handoff file for the next hub
        handoff: PathBuf,
        /// The program the next hub runs in; the default is this hub's
        #[arg(long, value_enum)]
        harness: Option<Harness>,
    },
    /// Put a worker on a todo card
    ///
    /// Writes the card's handoff from its Context, criteria and
    /// Decisions, picks the model, moves the card to active and starts
    /// its worker, as hub launch does. It refuses a card that is not
    /// todo, has no criteria, waits on another card, or whose project
    /// has no row in hub-projects.toml. Run it to start a todo card.
    #[command(after_help = "Example: hub start DEMO-KB-007 --dry-run")]
    Start {
        #[command(flatten)]
        run: RunArg,
        /// The todo card's key, such as DEMO-KB-007
        key: CardKey,
        /// What the worker does with the card
        #[arg(long, value_enum, default_value = "impl")]
        role: Role,
        /// The worker's model and effort; the default asks the
        /// routing script
        #[arg(long)]
        model: Option<String>,
        /// Print the handoff and start nothing
        #[arg(long)]
        dry_run: bool,
        /// With --dry-run, print the handoff's path and the model
        #[arg(long, requires = "dry_run")]
        json: bool,
    },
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
    Launch {
        #[command(flatten)]
        run: RunArg,
        /// The worker's agent name, such as demo-kb-007-impl
        name: AgentName,
        /// The handoff file the worker reads first
        handoff: PathBuf,
        /// The worker's OpenCode model and effort
        #[arg(long, required_unless_present = "successor")]
        model: Option<String>,
        /// Open in the workspace with this label, made when missing
        #[arg(long, value_name = "LABEL")]
        workspace: Option<String>,
        /// Start this session's successor beside it, on its model
        #[arg(long, conflicts_with_all = ["model", "workspace"])]
        successor: bool,
    },
    /// Take on an old hub or worker
    ///
    /// Run it when hub next prints no hub handoff for NAME, or when an
    /// auto run is over. NAME is an older hub of this run that no hub
    /// handoff named, or an auto hub such as auto-hub-2. It writes the
    /// handoff for NAME's session review, so hub clean closes NAME once
    /// it is idle. When NAME is a worker that hub launch did not
    /// start, hub watch watches it from now on.
    #[command(after_help = "Example: hub adopt kanban-hub-3")]
    Adopt {
        #[command(flatten)]
        run: RunArg,
        /// The older hub's or worker's agent name
        name: AgentName,
    },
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
    Clean {
        #[command(flatten)]
        run: RunArg,
        /// Print what it would do, and change nothing
        #[arg(long)]
        dry_run: bool,
        /// Clean each run whose hub is open
        #[arg(long, conflicts_with = "run")]
        open_runs: bool,
    },
    /// Close one tab, keep its ID
    ///
    /// Parks one to-park session now, rather than waiting for hub
    /// clean. It saves the session's ID, adds it to its card and closes
    /// its tab. A later hub send reopens it. A session in another state
    /// stays, and the reason prints.
    #[command(after_help = "Example: hub park docs-fix")]
    Park {
        #[command(flatten)]
        run: RunArg,
        /// The session's agent name
        name: AgentName,
    },
    /// Close one worker's tab now
    ///
    /// Saves the worker's session on its card, then closes its tab. A
    /// worker in its turn stays unless --force is given. A hub stays,
    /// and so does a tab that holds other work.
    #[command(after_help = "Example: hub stop docs-fix")]
    Stop {
        #[command(flatten)]
        run: RunArg,
        /// The worker's agent name
        name: AgentName,
        /// Stop the worker even in its turn
        #[arg(long)]
        force: bool,
    },
    /// The steps of an auto run
    ///
    /// An auto run works a list of cards the user approved, without the
    /// user, until each stops at a pull request or a question. Run its
    /// steps in the order todo, check, approve, now. Each step needs
    /// --run DIR, the auto run's folder. In a hub's pane, $HUB_RUN is
    /// that hub's own folder.
    #[command(after_help = "Example: hub auto check --run /tmp/run2")]
    Auto {
        #[command(subcommand)]
        step: AutoStep,
    },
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
    Flag {
        /// The session's agent name, or none
        /// for the session that runs this
        name: Option<AgentName>,
        /// One line on what the session waits for
        #[arg(long)]
        why: Option<String>,
    },
    /// Clear the "needs you" mark
    ///
    /// Ends the wait that hub flag saved, logs the reason, and
    /// removes the mark. Run it when you send the session the
    /// user's answer. It refuses without --why, and ends no
    /// question. It works for a session that is gone. With
    /// --machine it only removes the mark.
    #[command(after_help = "Example: hub unflag docs-fix \\\n  --why \"answered\"")]
    Unflag {
        /// The session's agent name
        name: AgentName,
        /// One line on why the wait ended
        #[arg(long)]
        why: Option<String>,
    },
    /// Is an OpenCode session alive
    ///
    /// Reads this machine's OpenCode database and prints the message
    /// count, the newest time, the last tool, and working, finished or
    /// stopped. It sees subagents that Herdr does not list. Run it
    /// before you call a session dead.
    #[command(after_help = "Example: hub alive ses_0a1b2c3d4e5f")]
    Alive {
        /// The OpenCode session ID, or a Pi session file, which hub
        /// cannot read yet
        session: String,
    },
    /// Approval requests and state
    ///
    /// Reads the approval request files and prints each live
    /// session's requests from the last day, and every open request,
    /// with its state, one of pending, approved, running, declined, ran,
    /// interrupted, expired, needs a newer hub or unknown version. Only
    /// pending waits on the user. Run it before you tell the user an
    /// approval waits.
    #[command(after_help = "Example: hub requests --json")]
    Requests {
        /// Print the same facts as JSON
        #[arg(long)]
        json: bool,
    },
    /// Show a tab or the next hub
    ///
    /// With a name, shows that session's tab. With none, shows the hub
    /// after the one you look at, in sidebar order, wrapping to the
    /// first. A hub is an agent whose name ends in -hub-N. In Herdr,
    /// the prefix key then shift+h runs `hub go`.
    #[command(after_help = "Example: hub go docs-fix")]
    Go {
        /// The session to show, or none for the next hub
        name: Option<AgentName>,
    },
    /// Put hubs at the sidebar top
    ///
    /// Moves every hub's workspace on this machine to the top of the
    /// sidebar. Hubs named kanban-hub-N come first, then the desk, then
    /// the other hubs. It also cuts the agent list to the front hubs,
    /// the agents on the desk and the sessions that wait on the user.
    /// A hub runs it when it starts.
    #[command(after_help = "Example: hub gather")]
    Gather,
    /// Make the user's desk
    ///
    /// Makes the desk workspace when it is missing, with hub board in
    /// its first tab and a shell in its second. Then it moves the desk
    /// below the hubs named kanban-hub-N, as hub gather does. Run it to
    /// set up the workspace you watch from a phone. Its steps put an
    /// agent on the desk, take it off, or set its place.
    #[command(after_help = "Example: hub desk")]
    Desk {
        #[command(subcommand)]
        step: Option<DeskStep>,
    },
    /// Put back hubs and desk
    ///
    /// Sets the agent list again on this machine. It shows the front
    /// hub, then the agents on the desk in tab order, then the sessions
    /// that wait on the user. It moves no workspace. The pde.hub Herdr
    /// plugin runs it when Herdr starts, when it detects an agent and
    /// when a pane or tab moves, and hub watch runs it every 5
    /// seconds.
    #[command(after_help = "Example: hub restore-sidebar")]
    RestoreSidebar {
        /// Also run hub board in the desk's first pane when its shell
        /// runs nothing
        #[arg(long)]
        start_board: bool,
    },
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
    #[command(group(ArgGroup::new("output").args(["print", "dump", "control", "json"])))]
    Board {
        /// One screen as text
        #[arg(long)]
        print: bool,
        /// One screen's elements as JSON
        #[arg(long)]
        dump: bool,
        /// Read steps from stdin
        #[arg(long, hide = true)]
        control: bool,
        /// One read as JSON
        #[arg(long)]
        json: bool,
        /// With --json, list every todo card
        // clap drops `requires` when a flag that excludes --json is
        // given, so each such flag is named here.
        #[arg(
            long,
            requires = "json",
            conflicts_with_all = ["print", "dump", "control", "listen", "send"]
        )]
        todo: bool,
        /// Also take steps from --send
        #[arg(long, conflicts_with = "output")]
        listen: bool,
        /// Do one step, print JSON
        #[arg(
            long,
            value_name = "STEP",
            conflicts_with_all = ["output", "listen"]
        )]
        send: Option<String>,
        /// Draw size, 40x16 default
        #[arg(
            long,
            value_name = "COLSxROWS",
            default_value = "40x16",
            hide_default_value = true,
            requires = "output",
            conflicts_with = "json"
        )]
        size: ScreenSize,
    },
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

#[derive(clap::Subcommand)]
pub enum RulesCommand {
    /// Move ended rules to rules-archive.md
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
    /// asks the user, and after a yes takes that rule out and adds
    /// RULE at the end of the list. Exit 3 means no answer yet; run
    /// the same command again later. Any other exit above 0 prints
    /// what to do.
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

#[derive(clap::Subcommand)]
pub enum WatchStep {
    /// Name this hub and start the watch
    ///
    /// Names the hub in this pane as the run's hub, so the watch serves
    /// the run, and starts the watch when none runs on this machine.
    /// Run it once when the hub starts.
    #[command(after_help = "Example: hub watch start")]
    Start {
        #[command(flatten)]
        run: RunArg,
    },
    // The loop that systemd and `run_watch_start` run, never typed by
    // hand.
    #[command(hide = true)]
    Run,
    // The runner the watch starts for each due job of
    // `~/.config/pde/hub-jobs.toml`. A person may run it to try a job.
    #[command(hide = true)]
    Job {
        /// The job's name in the job file
        name: String,
        /// Records the run as started by the watch, not by hand
        #[arg(long, hide = true)]
        by_watch: bool,
    },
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
    /// each change to run.md.
    #[command(after_help = "Example: hub auto check --run /tmp/run2")]
    Check {
        #[command(flatten)]
        run: AutoRunArg,
    },
    /// Save run.md with the user's reply
    ///
    /// Saves the checked run.md with the user's reply, once. The reply
    /// has to be approve run N, word for word, unless --given says the
    /// user's own words name exactly the run's cards. Run it when the
    /// user answers the run's question.
    #[command(after_help = "Example: hub auto approve 2 \\\n  \"approve run 2\" --run /tmp/run2")]
    Approve {
        #[command(flatten)]
        run: AutoRunArg,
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

// `hub picks` alone lists the picks. Hubs run these actions to file or
// switch one.
#[derive(clap::Subcommand)]
pub enum PicksAction {
    /// Turn a question into a pick
    ///
    /// Adds a Pick line under the title of the card's open question,
    /// with the choice its Recommended line starts with. It refuses an
    /// item that has a Pick line already, a Recommended line that names
    /// no single choice, and, while the user is here, a card on no live
    /// auto run's list. Run it for a question already open when the
    /// work should go on.
    #[command(after_help = "Example: hub picks add DEMO-KB-007 Q3")]
    Add {
        /// The card's key, such as DEMO-KB-007
        key: CardKey,
        /// The question's number on the card, such as Q3
        #[arg(value_parser = parse_question_number)]
        number: u32,
    },
    /// Switch a pick to another choice
    ///
    /// Adds a Pick line with LABEL under the item's title, above its other
    /// lines, and a pick-changed note with REASON to the card's Log. LABEL
    /// must be a choice of the question, in its own letter case. An auto
    /// hub runs it when a rule or decision of the user names another
    /// choice, so it refuses a card on no live auto run's list.
    #[command(
        after_help = "Example: hub picks change DEMO-KB-007 \\\n  Q3 B \"the user's rule names B\""
    )]
    Change {
        /// The card's key, such as DEMO-KB-007
        key: CardKey,
        /// The question's number on the card, such as Q3
        #[arg(value_parser = parse_question_number)]
        number: u32,
        /// The new choice's label, such as B
        label: String,
        /// Why, on one line
        reason: String,
    },
}

// `hub desk` alone makes the desk. Hubs run these steps only when the
// user asks, as the `herdr-hub` skill says.
#[derive(clap::Subcommand)]
pub enum DeskStep {
    /// Put an agent on the desk
    ///
    /// Moves the agent's pane into the desk as its last tab, named
    /// after the agent. The go to agent list then shows it below the
    /// hubs, and after a Herdr restart too.
    #[command(after_help = "Example: hub desk add routine")]
    Add {
        /// The agent's name
        name: AgentName,
    },
    /// Take an agent off the desk
    ///
    /// Moves the agent's pane out of the desk into a new workspace
    /// named after the agent. The go to agent list then shows it only
    /// while it waits on the user.
    #[command(after_help = "Example: hub desk rm routine")]
    Rm {
        /// The agent's name
        name: AgentName,
    },
    /// Set an agent's place on the desk
    ///
    /// Moves the agent's tab so it is the Nth agent on the desk, 1
    /// first. The go to agent list shows the desk in this order.
    #[command(after_help = "Example: hub desk move routine 1")]
    Move {
        /// The agent's name
        name: AgentName,
        /// Its place among the desk's agents, 1 first
        place: usize,
    },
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
            Command::Away => "away",
            Command::Back => "back",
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
            Command::Gather => "gather",
            Command::Desk { .. } => "desk",
            Command::RestoreSidebar { .. } => "restore-sidebar",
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
fn parse_question_number(text: &str) -> Result<u32, String> {
    let digits = text.strip_prefix(['Q', 'q']).unwrap_or(text);
    match digits.parse::<u32>() {
        Ok(number) if number > 0 => Ok(number),
        _ => Err(format!("'{text}' is not a Q number, such as Q3 or 3")),
    }
}

/// Reads a pick number, given as `P2` or `p2`.
fn parse_pick_number(text: &str) -> Result<u32, String> {
    let digits = text.strip_prefix(['P', 'p']).unwrap_or(text);
    match digits.parse::<u32>() {
        Ok(number) if number > 0 => Ok(number),
        _ => Err(format!("'{text}' is not a P number, such as P2")),
    }
}

/// Reads `--since` as a local date, which means its midnight, or a
/// local date and time, such as `2026-12-16T09:00` or
/// `2026-12-16 09:00`, the form `hub typed` prints.
fn parse_since(text: &str) -> Result<DateTime, String> {
    let with_time = ["%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M"]
        .into_iter()
        .find_map(|format| DateTime::strptime(format, text).ok());
    with_time
        .or_else(|| {
            Date::strptime("%Y-%m-%d", text)
                .ok()
                .map(|date| date.to_datetime(Time::midnight()))
        })
        .ok_or_else(|| format!("'{text}' is not a date such as 2026-12-16 or 2026-12-16T09:00"))
}

/// Reads `--program` as a saved program name, such as `pi`.
fn parse_program(text: &str) -> Result<ProgramName, String> {
    ProgramName::from_saved_name(text).ok_or_else(|| {
        let names = ProgramName::ALL.map(ProgramName::to_saved_name);
        format!("'{text}' is not one of {}", names.join(", "))
    })
}

/// Reads `--date` as a local date, such as `2026-12-16`.
fn parse_date(text: &str) -> Result<Date, String> {
    Date::strptime("%Y-%m-%d", text)
        .map_err(|_| format!("'{text}' is not a date such as 2026-12-16"))
}

/// The item `hub answer` answers, by the number the user or agent gave.
#[derive(Debug, PartialEq, Eq)]
pub enum AnswerTarget {
    /// A question number from `hub waiting`, such as `Q2`.
    Question(u32),
    /// A pick number from `hub picks`, such as `P2`.
    Pick(u32),
    /// A card's own item number, such as `DEMO-KB-007 Q3`.
    CardItem(CardKey, u32),
}

/// Splits `hub answer`'s values, `Q2 ANSWER`, `P2 ANSWER` or
/// `KEY Q3 ANSWER`, into the item they name and the answer.
///
/// # Errors
///
/// `HubError::Usage` for a bad number or card key.
pub fn read_answer_values(values: &[String]) -> Result<(AnswerTarget, &str), HubError> {
    match values {
        [number, answer] if number.starts_with(['P', 'p']) => {
            let number = parse_pick_number(number).map_err(HubError::Usage)?;
            Ok((AnswerTarget::Pick(number), answer))
        }
        [number, answer] => {
            let number = parse_question_number(number).map_err(HubError::Usage)?;
            Ok((AnswerTarget::Question(number), answer))
        }
        [key, number, answer] => {
            let key = key.parse().map_err(HubError::Usage)?;
            let number = parse_question_number(number).map_err(HubError::Usage)?;
            Ok((AnswerTarget::CardItem(key, number), answer))
        }
        _ => Err(HubError::Usage(
            "hub answer takes Q2 ANSWER, P2 ANSWER or KEY Q3 ANSWER".to_owned(),
        )),
    }
}

/// Where `hub ask` saves a question.
#[derive(Debug)]
pub enum AskTarget<'a> {
    /// A card's Open Questions.
    Card(CardKey),
    /// The session waits file, as a question of this session.
    Session(&'a AgentName),
}

/// Splits `hub ask`'s values, `KEY FILE`, or `FILE` with `--session`,
/// into where the question goes and the question file.
///
/// # Errors
///
/// `HubError::Usage` for a bad card key, a key with `--session`, or
/// a file with neither.
pub fn read_ask_values<'a>(
    values: &'a [String],
    session: Option<&'a AgentName>,
) -> Result<(AskTarget<'a>, &'a Path), HubError> {
    match (values, session) {
        ([key, file], None) => {
            let key = key.parse().map_err(HubError::Usage)?;
            Ok((AskTarget::Card(key), Path::new(file)))
        }
        ([file], Some(name)) => Ok((AskTarget::Session(name), Path::new(file))),
        _ => Err(HubError::Usage(
            "hub ask takes KEY FILE, or --session NAME FILE".to_owned(),
        )),
    }
}

/// Reads the reply `hub answer --wait` takes, which is `ANSWER` or
/// `--drop REASON`, never both.
///
/// # Errors
///
/// `HubError::Usage` for both, neither, or more than one value.
pub fn read_wait_reply(
    values: &[String],
    drop_reason: Option<&str>,
) -> Result<WaitReply, HubError> {
    match (values, drop_reason) {
        ([answer], None) => Ok(WaitReply::Answer(answer.clone())),
        ([], Some(reason)) => Ok(WaitReply::Drop(reason.to_owned())),
        _ => Err(HubError::Usage(
            "hub answer --wait ID takes ANSWER, or --drop REASON".to_owned(),
        )),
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
        | Command::Away
        | Command::Back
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
        | Command::Gather
        | Command::Desk { .. }
        | Command::RestoreSidebar { .. }
        | Command::Board { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    /// Each visible command and `hub auto` step needs a paragraph for its
    /// `--help` and an example of itself. Without them the user guesses
    /// from a one-line summary. An example copied from another command
    /// would show the wrong usage.
    #[test]
    fn command_help_has_long_text_and_example() {
        let hub = Cli::command();
        let auto = hub.find_subcommand("auto").unwrap();
        let desk = hub.find_subcommand("desk").unwrap();
        let picks = hub.find_subcommand("picks").unwrap();
        let commands = hub
            .get_subcommands()
            .filter(|command| !command.is_hide_set())
            .map(|command| (format!("hub {}", command.get_name()), command))
            .chain(
                auto.get_subcommands()
                    .map(|step| (format!("hub auto {}", step.get_name()), step)),
            )
            .chain(
                desk.get_subcommands()
                    .map(|step| (format!("hub desk {}", step.get_name()), step)),
            )
            .chain(
                picks
                    .get_subcommands()
                    .map(|step| (format!("hub picks {}", step.get_name()), step)),
            );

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

    /// The user replies with the number as the hub lists it, such as
    /// `Q2` or `P2`, and agents still name a card's own number, such as
    /// `DEMO-KB-007 Q3`. Reading one form as another records the answer
    /// on the wrong item.
    #[test]
    fn read_answer_values_tells_forms_apart() {
        let numbered = ["q2".to_owned(), "A".to_owned()];
        let pick = ["p2".to_owned(), "A".to_owned()];
        let card = ["DEMO-KB-007".to_owned(), "3".to_owned(), "A".to_owned()];

        let key: CardKey = "DEMO-KB-007".parse().unwrap();
        assert_eq!(
            read_answer_values(&numbered).unwrap(),
            (AnswerTarget::Question(2), "A")
        );
        assert_eq!(
            read_answer_values(&pick).unwrap(),
            (AnswerTarget::Pick(2), "A")
        );
        assert_eq!(
            read_answer_values(&card).unwrap(),
            (AnswerTarget::CardItem(key, 3), "A")
        );
    }

    /// A worker runs `hub ask KEY FILE`, and a hub runs
    /// `hub ask --session NAME FILE`. Reading one form as the other, or
    /// the two values in the wrong order, files the question in the
    /// wrong place.
    #[test]
    fn read_ask_values_tells_forms_apart() {
        let card = ["DEMO-KB-007".to_owned(), "card.md".to_owned()];
        let session = ["session.md".to_owned()];
        let key: CardKey = "DEMO-KB-007".parse().unwrap();
        let name: AgentName = "docs-fix".parse().unwrap();

        let (card_target, card_file) = read_ask_values(&card, None).unwrap();
        let (session_target, session_file) = read_ask_values(&session, Some(&name)).unwrap();

        assert!(matches!(card_target, AskTarget::Card(found) if found == key));
        assert_eq!(card_file, Path::new("card.md"));
        assert!(
            matches!(session_target, AskTarget::Session(found) if found.as_str() == "docs-fix")
        );
        assert_eq!(session_file, Path::new("session.md"));
    }

    /// `hub answer --wait` logs an answer and a drop under different
    /// words. Reading one as the other tells the session its question
    /// was dropped when the user answered it.
    #[test]
    fn read_wait_reply_tells_answer_from_drop() {
        let answer = read_wait_reply(&["A".to_owned()], None).unwrap();
        let dropped = read_wait_reply(&[], Some("moot")).unwrap();

        assert!(matches!(answer, WaitReply::Answer(text) if text == "A"));
        assert!(matches!(dropped, WaitReply::Drop(reason) if reason == "moot"));
    }

    /// A hub passes the day a question was asked, or a time `hub
    /// typed` printed, to `--since`. Refusing either form, or reading a
    /// date and time as the date alone, shows the wrong messages.
    #[test]
    fn parse_since_reads_date_or_date_time() {
        let cases = [
            ("date", "2026-12-16", "2026-12-16T00:00:00"),
            ("date-and-time", "2026-12-16T09:30", "2026-12-16T09:30:00"),
            ("printed-time", "2026-12-16 09:30", "2026-12-16T09:30:00"),
        ];

        for (case_name, text, expected) in cases {
            let parsed = parse_since(text).map(|time| time.to_string());

            assert_eq!(parsed.as_deref(), Ok(expected), "{case_name}");
        }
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
                Command::Status {
                    run: RunArg { run: None },
                    json: false,
                },
                true,
            ),
            (
                "send",
                Command::Send {
                    run: RunArg { run: None },
                    name: name.clone(),
                    message: Some("Rebase on main.".to_owned()),
                    file: None,
                },
                true,
            ),
            (
                "flag",
                Command::Flag {
                    name: Some(name.clone()),
                    why: None,
                },
                true,
            ),
            (
                "unflag",
                Command::Unflag {
                    name: name.clone(),
                    why: None,
                },
                true,
            ),
            (
                "alive",
                Command::Alive {
                    session: "ses_0a1b2c3d4e5f".to_owned(),
                },
                false,
            ),
            (
                "clean",
                Command::Clean {
                    run: RunArg { run: None },
                    dry_run: false,
                    open_runs: false,
                },
                false,
            ),
            (
                "park",
                Command::Park {
                    run: RunArg { run: None },
                    name: name.clone(),
                },
                false,
            ),
            ("go", Command::Go { name: None }, false),
            ("gather", Command::Gather, false),
            ("desk", Command::Desk { step: None }, false),
        ];

        for (case_name, command, expected) in cases {
            assert_eq!(can_take_machine(&command), expected, "{case_name}");
        }
    }
}
