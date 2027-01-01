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
// paragraphs after it show in `hub COMMAND --help` and say what the
// command does and when to use it. `max_term_width` makes clap wrap
// help at 40 columns to fit a phone screen. clap splits a long example
// at any space, so wrap examples by hand with a shell `\`.
//
// A step or a flag is explained in its `///` lines in the command
// file. After what a command does, its comment here lists what it
// prints, its exit codes and the files it reads, one paragraph per
// line or case, since clap joins the lines of a paragraph. `make docs`
// copies every `-h` and `--help` into `docs/reference/short-help.md`
// and `docs/reference/full-help.md`.

/// Watch, message and tidy a hub's sessions.
///
/// Exit codes:
///
/// Exit 0 means the command is done. Its output goes to standard
/// output.
///
/// Exit 1 means a tool such as Herdr, card, git or a file failed.
///
/// Exit 2 means wrong usage, such as a bad name or no run folder.
///
/// Exit 3 means the command is not done, for the reason given.
///
/// Each failure prints its reason to standard error, starting with
/// "hub: ". Usage mistakes caught before the command runs start
/// with "error:" instead. A later failure after an earlier step
/// finished says hub: DONE, but REASON. The exit code is the failed
/// step's code.
///
/// Run folder:
///
/// Commands marked * in hub --help use --run DIR after the command
/// name, else HUB_RUN, else a folder under
/// ~/.local/state/herdr-hub.*.
///
/// Without --run or HUB_RUN, they use the folder whose hub next
/// runs now. When two or more hub next commands run, auto runs are
/// skipped. An auto run has an approved.md file.
///
/// When no hub next runs, they use the folder whose events.jsonl
/// changed last. They print hub: no hub next is running, so using
/// DIR to standard error.
///
/// They exit 2 with no run folder at DIR when the folder does not
/// exist.
///
/// They exit 2 with no run folder; no hub here wrote events yet, so
/// pass --run DIR when they find no run folder.
///
/// They exit 2 with no run folder; N hubs run here, so pass --run
/// with one of DIRS when more than one hub runs.
///
/// Auto steps never search for a folder. They use --run DIR, else
/// HUB_RUN. Without either, they exit 2 with no run folder; pass
/// --run DIR or set HUB_RUN.
///
/// The run folder holds these files:
///
/// report-NAME.md is a worker's unread report.
///
/// report-NAME.HHMM.read is a report the hub read.
///
/// notes.md logs the hub's notes. Each entry is a - HHMM text line
/// under a ## YYYY-MM-DD heading for that day.
///
/// events.jsonl records what hub has done, one JSON object per
/// line.
///
/// sends/ holds messages that wait or may not have arrived.
///
/// timed/ holds messages that hub at stores until their time.
///
/// waits/ has one file per worker waiting on a long job.
///
/// rules.md holds the user's rules, one - line per rule.
///
/// rules-archive.md holds ended rules and the old line of each
/// changed rule. hub rules prune or hub approval moves them there.
///
/// rules-approved.json holds the SHA-256 of each approved rules.md
/// line. hub rules import reads it.
///
/// rules-adopt-pending is the installer's {"until": DATE} marker.
/// Through DATE, rules without approval in rules-approved.json stay
/// live.
///
/// --machine:
///
/// hub --machine LABEL sends Herdr calls to the SSH machine saved
/// in Herdr as LABEL. Only status, send, flag and unflag take this
/// option. Other commands exit 2 with COMMAND works on this machine
/// only.
///
/// Environment:
///
/// HUB_RUN sets the run folder when --run is not given.
///
/// HUB_POLL_SECONDS sets how often next, watch and handoff check.
/// It defaults to 5. A value that is not a number exits 2.
///
/// HERDR_SOCKET_PATH sets Herdr's socket. The default is
/// ~/.config/herdr/herdr.sock.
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
    // line, and `hub_help_list_matches_each_command`, a drift test in
    // `tests/drift/help_list.rs`, fails when they differ. clap starts
    // `{after-help}` with a blank line of its own.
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
  approval Check or write an approval
  ask      Put a question on a card
  answer   Save the user's answer
  picks    List, add and change picks
  groom    Suggest cards and changes
  proposal Read or decide a proposal
  away     Save that the user is away
  back     Save that the user is back
  typed    Print what the user typed
  week     Count last week's messages
  transcript Print sessions as JSON
  usage    Print a day's model steps
  timeline Print a card's history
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
    ///
    /// Output details:
    ///
    /// The hub's own line adds : hand off now after its context reaches
    /// 150k.
    ///
    /// The away state is user here or user away since 17:51. On another
    /// day, the time includes its date, such as user away since
    /// 2026-12-13 17:51.
    ///
    /// watch running means this machine's hub watch, the one watch
    /// start checks. hub next running means a next waiting for this run
    /// folder. Either may say stopped. A next exits after each line, so
    /// the hub starts another right away.
    ///
    /// The board line says board: REASON when card fails.
    ///
    /// blocked N, oldest N days appears only when a card is blocked.
    /// Blocked cards wait on people outside the team and have no limit.
    /// hub next never counts them.
    ///
    /// open N counts sessions per state. unread N: NAMES lists sessions
    /// with unread reports.
    ///
    /// Session states are working, hub, flagged, kept, to-close,
    /// to-park and parked. hub means it waits on the hub. flagged means
    /// it waits on the user. kept means it finished, but WHY says what
    /// keeps it open. to-close means it finished and hub clean closes
    /// its tab. to-park means it finished while its card waits, and hub
    /// clean parks it. parked means it has no tab and can reopen.
    ///
    /// A flagged session with WHY open question has a todo, active,
    /// in-review or blocked card with an open question. A pick without
    /// a Held: line does not count. Its work continues without the
    /// user.
    ///
    /// A hub session with WHY never reported is idle, its card's work
    /// continues, and it has never reported. The hub adopts it.
    ///
    /// no session: names active and in-review cards that no session
    /// works on.
    ///
    /// away: away.json could not be read, so the user counts as here:
    /// REASON appears at the end if ~/.local/state/pde/away.json cannot
    /// be read. The hub's own line then says user here.
    ///
    /// away: no OpenCode session got the away line for 17:51; check the
    /// pde-away plugin appears at the end ten minutes after the user
    /// goes away. The plugin tells each OpenCode session the user is
    /// away and saves the start time in
    /// ~/.local/state/pde/away-shown.json. The line appears if that
    /// file names a different start time or cannot be read. It never
    /// appears if the file is absent, such as when the plugin is not
    /// installed.
    ///
    /// With --json, status prints the same facts as one JSON object,
    /// except for the away state. hub board --json gives that state as
    /// away_since.
    #[command(after_help = "Example: hub status --json")]
    Status(sessions::status::StatusArgs),
    /// Wait for news, print one line
    ///
    /// Waits until something needs the hub, such as a new report, a
    /// blocked session or a finished one. Then it prints one line and
    /// exits. A hub keeps one running in the background and starts it
    /// again after each line. A newer one makes an older one exit.
    ///
    /// While it waits, it sends held messages. At most once a minute
    /// it reads the board and finds finished sessions and the cards a
    /// merge left open. It never closes or parks a session.
    ///
    /// Output:
    ///
    /// next prints one line, or two with a warning, and exits 0. Each
    /// report version, blocked state, timed message and board crossing
    /// prints once.
    ///
    /// report NAME (hub 131k) means NAME wrote a report.
    ///
    /// missed report NAME (hub 131k) means the report waited 10 minutes
    /// with no next line.
    ///
    /// blocked NAME (hub 131k) means NAME waits for the user.
    ///
    /// pr check failed DEMO-12 PR #498 (hub 131k) means checks for the
    /// pull request linked from card DEMO-12 changed to failing.
    ///
    /// request finished A0016cd declined: merge #20, demo/app (hub
    /// 131k) means an approval request filed by a session in this run
    /// is no longer open.
    ///
    /// capacity available: 2 of 3 active, 4 ready (hub 131k) means a
    /// worker slot opened, or a todo card became ready while a slot was
    /// open.
    ///
    /// no report from NAME after a prod (hub 131k) means watch prodded
    /// NAME once for an owed report, then NAME stayed idle for 10 more
    /// minutes without reporting. next skips this line once NAME has
    /// reported.
    ///
    /// rebase needed DEMO-12: behind by 3 (hub 131k) means the branch
    /// of card DEMO-12 lacks 3 commits of the repository's default
    /// branch. A branch stacked on another card's branch is also
    /// compared with the default branch, not with its parent branch. A
    /// branch whose text conflicts with the default branch prints
    /// rebase needed DEMO-12: conflict (2 files), where 2 counts the
    /// files in conflict. The line comes only while the card's worker
    /// runs on this PC, since the check reads that worker's worktree.
    /// The hub of the card's worker gets one line each time the default
    /// branch's newest commit changes, so no hub is woken twice for one
    /// commit. The check reads local refs and never runs git fetch, so
    /// a board read moves no ref and changes no worktree. It sees a
    /// remote commit only after a fetch in any worktree of the
    /// repository. A conflict that no rebase can settle, such as a
    /// binary file, prints no line. The card's next step is then
    /// resolve_conflict, and it shows in hub waiting. What a hub does
    /// with the line is in the herdr-hub skill's rebase.md. While no
    /// open run has the card's worker, as while its hub's pane
    /// restarts, the line waits for one. With --json, news is
    /// rebase_needed, name the card and detail the words after the
    /// colon.
    ///
    /// not sent NAME: REASON means a held message did not arrive.
    ///
    /// unsure NAME: REASON means a held message may have arrived.
    ///
    /// timed message to N sessions: PATH means a message stored with at
    /// reached its time and is held for each session. PATH is the file
    /// given to at with --file.
    ///
    /// board over its limit: active 18 of 16, in-review 18 of 12 means
    /// active or in-review has more cards than its limit.
    ///
    /// hand off now: hub at 152k means the hub should hand off now.
    ///
    /// to-close NAMES: WHY; run hub clean lists finished sessions once.
    /// The same line names to-park sessions.
    ///
    /// card open after merge KEY: WHY means card merged left KEY in its
    /// stage, and WHY gives the reason, such as 3 unticked in
    /// Acceptance Criteria. It prints once for each reason. A new run
    /// prints it again until the card closes or gets a next: note.
    ///
    /// no hub handoff for OLD -> hub adopt OLD means an older hub in
    /// the run is open and no handoff named it. Each hub sees this once
    /// for each OLD.
    ///
    /// review started NAME means --start-reviews started a review of an
    /// old hub whose tab closed.
    ///
    /// review not started for OLD: REASON; start it from FILE with
    /// herdr-handoff appears only with --start-reviews when that review
    /// could not start.
    ///
    /// replaced by a newer hub next means another next took over.
    ///
    /// timeout (hub 131k) means no news arrived before --timeout.
    ///
    /// (hub -) replaces (hub 131k) when the hub's context is unknown.
    ///
    /// hub pane has no name -> herdr agent rename PANE NAME is a second
    /// line after every news line when Herdr gives the hub pane no
    /// name, as after its OpenCode restarts. status prints the same
    /// line with its problems. The context is still read by pane ID.
    /// hub handoff, hub adopt and hub watch start stop with that line
    /// until the pane has a name again.
    ///
    /// With --json, next prints one object with the same facts. Its
    /// second line is the hub_warning field.
    #[command(after_help = "Example: hub next --timeout 600")]
    Next(watch::next::NextArgs),
    /// Catch stalled workers
    ///
    /// One watch per machine prods a worker idle 10 minutes that owes a
    /// report and marks a blocked worker "needs you". A report that
    /// waits 10 minutes reaches the next hub next as missed report, or
    /// the phone when the hub is gone. A hub runs hub watch start once.
    /// hub report restarts a dead watch.
    ///
    /// Output:
    ///
    /// hub watch started; it watches the workers of NAME means watch
    /// start started the watch. hub watch runs; it watches the workers
    /// of NAME means watch start found a watch running on this machine.
    ///
    /// job clean ok prints when watch job clean ran the job. The last
    /// word says how it ended. A run past its timeout ends timed_out. A
    /// runner that got a signal is recorded as interrupted.
    ///
    /// job NAME already runs means watch job NAME found the job
    /// running. a scan already runs means watch wake found another scan
    /// running.
    ///
    /// Exit 3, hub watch reads only DIR/herdr-hub.* folders: watch
    /// start was given another run folder.
    ///
    /// Exit 3, hub watch run did not start: REASON: watch start could
    /// not start the watch.
    ///
    /// watch job exits 0 and prints job NAME and how it ended, whatever
    /// the job's result.
    ///
    /// watch wake exits 0 and prints nothing, or a scan already runs.
    /// This also applies when Herdr or the board read fails.
    ///
    /// watch wake exits 1 with hub: REASON if it cannot read or write
    /// its own file, list the runs folder, read the request folder or
    /// write a run's log.
    ///
    /// The watch is one program per machine, outside every chat. Every
    /// 5 seconds it reads each ~/.local/state/herdr-hub.* run that has
    /// a hub. It prods workers added to a run by start, launch or adopt
    /// when they have been idle for 10 minutes and owe a report. It
    /// prods once for each report owed. A worker owes its first report
    /// when added, then owes another for each message that reaches it.
    /// If two runs added a worker, the last run to add it owns it. A
    /// worker started by an older hub that added no workers is watched
    /// only after hub adopt NAME.
    ///
    /// If a worker is idle for another 10 minutes after a prod and has
    /// not reported, the next hub next prints no report from NAME after
    /// a prod. The watch also prods a worker whose wait ended. It marks
    /// an added, blocked worker needs you.
    ///
    /// Each minute the watch sets the mark of every worker on this PC,
    /// as hub flag does. A mark disappears within two minutes for a
    /// worker that is not blocked and has no saved wait. On its first
    /// pass on a PC, the watch saves a flag wait with text flagged
    /// before 1.0, no reason saved for each session marked by hand
    /// before waits were saved. It does not clear a mark on that first
    /// pass.
    ///
    /// When a report waits 10 minutes without a next line, the next hub
    /// next prints missed report NAME. If the run's hub is gone, the
    /// watch sends the phone a notice for reports from the last day. It
    /// never types into a hub's pane.
    ///
    /// The watch's lock and log are under ~/.local/state/pde/hub/. The
    /// hub-watch systemd user unit keeps it running on full installs.
    ///
    /// The watch asks each idle OpenCode session on this machine to
    /// hand off at 150k context tokens or more. It does this with or
    /// without a hub, but never asks a hub or a session in the desk
    /// workspace. The ask starts hub watch: your context is about 152k
    /// and names hub launch --successor. It asks again for each 20k
    /// more, such as at 170k and 190k. hub/handoff-asks.json saves the
    /// highest context asked for each session, so a restarted watch
    /// does not ask again at the same step.
    ///
    /// The watch reads ~/.local/state/pde/update.json, written by
    /// pde-installer update. For each new failed or skipped result, it
    /// sends one phone notice titled pde-installer update failed or
    /// pde-installer update skipped, with the reason. It sends nothing
    /// for the same result again, even after restart.
    /// hub/update-seen.json saves the last result.
    ///
    /// While the user is away, the watch reads the wait list once a
    /// minute, as hub waiting lists it. When new waits arrive since the
    /// last read, it sends one phone notice titled 1 new wait or N new
    /// waits. The notice names the first five waits as a session or
    /// card and its text, such as docs-fix needs the API key, then says
    /// +N more.
    ///
    /// hub/wait-notices.json saves each sent wait by ID and asked time,
    /// so each wait is sent once, even after restart. A wait that
    /// leaves the list and comes back, such as a card that stalls
    /// again, is sent again. The file drops a wait after one full read no
    /// longer lists it. A session flagged again gets a new asked time
    /// and is sent again. A read that cannot list every wait sends
    /// nothing and drops no saved wait.
    ///
    /// When the wait-notices file is missing, and at the start of each
    /// away period, the watch saves the waits then listed as sent and
    /// sends nothing. Thus a wait filed in the minute before hub away
    /// never reaches the phone. A file that does not parse stops these
    /// notices. The watch logs wait notice not sent with the parse
    /// error. To recover, delete wait-notices.json under
    /// ~/.local/state/pde/hub/. The next check saves the waits then
    /// listed and sends nothing.
    ///
    /// Once a minute the watch starts a scan, hub watch wake, which
    /// reads the board and hands each wakeup, such as a failed check or
    /// a needed rebase, to the hub that owns it. With no running hub, a
    /// scan reads only the cards that the names of local sessions and
    /// saved waits give, such as DEMO-12 for demo-12-impl, and hands
    /// nothing. Each scan that reads every run's log also writes the
    /// wakeups that no running hub could take, one per card, whole to
    /// hub/wake-faults.json. A scan with a running hub whose card list
    /// could not be read writes no file, so the last file stands. A
    /// scan with no running hub saves nothing in hub/wakeups.json, so a
    /// hub that starts later still gets each failed check and needed
    /// rebase.
    ///
    /// Once a minute the watch also looks for faults and writes them
    /// whole to hub/faults.json, even when it finds none. The board and
    /// hub waiting show the file's faults while the file is under 3
    /// minutes old. An older or missing file while a hub runs shows
    /// only hub watcher stopped. Each fault is one of these.
    ///
    /// NAME is not listening, N reports unread, when a hub's run holds
    /// a report unread for 10 minutes, no hub next waits in that run
    /// and the hub's pane is idle, done or blocked. A hub at work in a
    /// long turn gives no fault. Answer it by going to the hub's tab.
    ///
    /// N tabs belong to no live hub, the count of tabs whose sessions
    /// all belong to runs whose hub ended. hub clean --orphans
    /// --dry-run lists them.
    ///
    /// CARD PR #N fails, no hub to fix it, and the same with request
    /// REF STATE or needs a rebase, when a wakeup of a card with a
    /// session has no running hub to take it. The watch adds these from
    /// wake-faults.json while it is under 15 minutes old. With no hub,
    /// a finished request counts only when a scan with a hub saw it
    /// waiting. Answer it with hub status.
    ///
    /// Each check also does what hub restore does. Every 5 minutes, it
    /// sets missing go_to tags and the desk row on each saved machine
    /// where Herdr runs without the pde.hub plugin. It clears no tags
    /// or rows on those machines. Herdr's own filter lists their
    /// agents.
    ///
    /// The watch runs jobs from ~/.config/pde/hub-jobs.toml. chezmoi
    /// installs this file from chezmoi/dot_config/pde/hub-jobs.toml
    /// with three jobs: prs runs prs refresh every 10 minutes, clean
    /// runs hub clean --open-runs every 30 minutes, and groom runs hub
    /// groom every 2 hours, once the PC has been idle for an hour, as
    /// idle_for below says. An install
    /// overwrites edits to the installed file. Edit the repository copy
    /// and install it instead. The watch rereads the file each minute,
    /// so edits need no restart.
    ///
    /// Each [[job]] table may have only these fields:
    ///
    /// name has 1 to 32 lowercase letters, digits and hyphens. Names
    /// must be unique.
    ///
    /// every sets the interval, such as 30m or 2h. Write a day as 24h;
    /// 1d does not parse.
    ///
    /// run is a program and its arguments, run without a shell. The
    /// watch looks up programs on the hub-watch unit's PATH, which
    /// includes ~/.local/bin, ~/.local/share/aquaproj-aqua/bin,
    /// /usr/local/bin, /usr/bin and /bin. Programs elsewhere need their
    /// full path. The gh in ~/.local/bin is a wrapper that runs aqua's
    /// gh.
    ///
    /// timeout sets the maximum run time. It defaults to 10m.
    ///
    /// idle_for is optional. When set, the watch starts the job only
    /// after all sessions on this PC have been idle for that long, such
    /// as 1h. Hub sessions do not count, but all other sessions do,
    /// including sessions not started by a hub. The idle count starts
    /// again after a watch restart and after a failed check, such as
    /// when Herdr cannot list its agents.
    ///
    /// quiet_hours is optional. It blocks job starts between two local
    /// times, such as 22:00-07:00.
    ///
    /// when_away is optional. When true, the watch starts the job only
    /// while the user is away.
    ///
    /// A held-back job stays due. It starts in the first minute when
    /// every condition it names allows it. hub watch job NAME runs it
    /// at once.
    ///
    /// An example job runs once a day on an idle PC in daytime while
    /// the user is away:
    ///
    /// [[job]] with name tidy, every 24h, run hub clean --open-runs,
    /// idle_for 1h, quiet_hours 22:00-07:00 and when_away true.
    ///
    /// An older hub treats idle_for, quiet_hours and when_away as
    /// unknown fields and refuses hub groom with no --project. An older
    /// prs has no refresh command. To return to an older version,
    /// install it as usual and change nothing by hand. pde-installer
    /// install runs chezmoi apply --force, which restores that
    /// version's job file without a prs or groom job or those three
    /// fields.
    ///
    /// A file that does not parse, has an unknown field, a bad value or
    /// a duplicate name stops all jobs. The watch log explains why. The
    /// phone gets hub job file is broken once per broken file version,
    /// and once again after the watch restarts. A missing file means no
    /// jobs. Removing a job table stops its later runs, but a run
    /// already going continues until it ends or reaches its timeout.
    ///
    /// Once a minute, the watch starts hub watch job NAME --by-watch
    /// for each due job that is not still running. A job is due if it
    /// never ran, or its last run started at least its interval ago,
    /// less 30 seconds. Thus a 30m job runs every 30 minutes, not every
    /// 31. The watch starts at most 2 jobs per check and starts the
    /// rest on the next minute. When a job starts, the watch removes
    /// runs older than 90 days from runs.jsonl.
    ///
    /// Job files are under ~/.local/state/pde/hub/jobs/:
    ///
    /// runs.jsonl has one line per run: job, by (watch or hand),
    /// started, ended, result (ok, failed, timed_out or interrupted),
    /// exit when the command exited, tail with the last 5 output lines,
    /// and log.
    ///
    /// logs/NAME.log, named by the log field, holds the last run's full
    /// output.
    ///
    /// running/NAME.json marks a running job. A runner killed with
    /// SIGKILL leaves this file. The next run records that run as
    /// interrupted.
    ///
    /// runner.log holds output from each runner the watch starts, such
    /// as a failed phone notice.
    ///
    /// The first job run that does not end ok sends hub job NAME failed
    /// to the phone. The first later ok run sends hub job NAME works
    /// again. Further failures send no notices. prs refresh retries a
    /// failed fetch once after 5 seconds. A brief GitHub or network
    /// failure sends no notice. A longer outage sends hub job prs
    /// failed, then hub job prs works again.
    ///
    /// The watch can clear a hung network share when
    /// ~/.config/pde/hub-share.toml names a probe and a clear command.
    /// Without the file it does nothing. The file has exactly two
    /// fields, probe and clear. Each is a program and arguments run
    /// without a shell. chezmoi does not install this machine-specific
    /// file. The how-to guide for clearing a hung share sets it up for
    /// a Synology NAS. The watch rereads the file each minute, so edits
    /// need no restart.
    ///
    /// Each minute the watch starts the probe unless the previous probe
    /// is still running. A probe that runs for 30 seconds counts as a
    /// miss, as does every later minute it continues running. After 2
    /// misses in a row, the watch runs the clear command and stops it
    /// after 30 seconds. Clear output is saved in share-clear.log under
    /// ~/.local/state/pde/hub/.
    ///
    /// The watch clears at most once in 10 minutes. It measures that
    /// delay from the log's modified time, so the delay survives a
    /// watch restart. One hang gets at most 3 clears. The watch keeps
    /// the count in memory, so restarting the watch resets it. A hang
    /// ends, and the count resets, only when a probe exits 0. A probe
    /// error, such as a soft mount read while the server is down, ends
    /// no hang.
    ///
    /// The phone gets Hung share not cleared with the clear command's
    /// last output line when the clear command fails. It gets Hung
    /// share not cleared when the clear command ran but the next probe
    /// misses too.
    ///
    /// The phone gets Share clearing stopped once when a fourth clear
    /// in the same hang would be due. It gets Share answers again when
    /// a probe exits 0 after a clear.
    ///
    /// A share file parse failure and a probe error, such as a missing
    /// probe file, each add one line to the watch log. The share check
    /// runs on its own thread, so a card call waiting on the hung share
    /// does not delay the clear. When that thread ends, the watch log
    /// says share check stopped.
    #[command(after_help = "Example: hub watch start")]
    Watch(watch::watch::WatchArgs),
    /// Deliver, or hold until free
    ///
    /// Sends a message to a session at once when it can take it.
    /// Otherwise the hub holds it, and hub next sends it later, oldest
    /// first. A parked session first reopens in a new tab. Use it for
    /// every message to a session, and --file for long text. It works
    /// with --machine.
    ///
    /// "hub: " starts each delivered message, so the worker tells it
    /// from the user's own words.
    ///
    /// Output:
    ///
    /// sent NAME means the message was delivered.
    ///
    /// held NAME: WHY means the message was held. WHY is it is blocked,
    /// the user is in its pane, 1 older message waits, KIND takes
    /// messages when idle, or its state is unknown.
    ///
    /// reopening NAME; held until it starts means NAME was parked.
    ///
    /// sent OTHER (NAME handed off to it) means NAME handed off on its
    /// card.
    ///
    /// Exit 1, "not sent NAME: REASON": the message did not arrive.
    ///
    /// Exit 1, "unsure NAME: REASON; see sends/FILE": the message may
    /// have arrived.
    #[command(after_help = "Example: hub send docs-fix \\\n  --file /tmp/msg.md")]
    Send(messages::send::SendArgs),
    /// Send a message later today
    ///
    /// Stores a message for HH:MM today, in this machine's local time.
    /// At that time hub next holds it for each session and sends it as
    /// it sends other held messages. --all means every live worker at
    /// that time, a session on a card or that has reported, never a
    /// hub. A time already past exits 2. Delete the stored file to
    /// cancel it.
    ///
    /// Output:
    ///
    /// at 20:00 to NAMES: FILE means the message was stored for the
    /// named sessions. FILE is the stored file in timed/.
    ///
    /// at 20:00 to every live worker: FILE means the message was stored
    /// with --all.
    ///
    /// Exit 2, "20:00 has passed today; give a later time": the time is
    /// not after now.
    #[command(after_help = "Example: hub at 20:00 --all \\\n  --file /tmp/resume.md")]
    At(messages::at::AtArgs),
    /// Print and archive a report
    ///
    /// Prints a worker's report and archives it, so it no longer counts
    /// as unread. Then it lists the other unread reports. Run it when
    /// hub next prints a report line. --note also adds a line to
    /// notes.md, and --card adds that line to the card's Log.
    ///
    /// Output:
    ///
    /// The report's text prints when NAME has an unread report. The
    /// report file is then renamed to report-NAME.HHMM.read.
    ///
    /// unread: NAMES or unread: - is the last line. It names the other
    /// unread reports, or - when none remain.
    ///
    /// Exit 3, "no unread report from NAME": NAME has no unread report.
    ///
    /// Exit 2, "NAME holds no card key; pass --card KEY": --card gives
    /// no KEY and NAME holds none.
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
    ///
    /// hub finds the session that runs it by OPENCODE_SESSION_ID,
    /// else by PI_SESSION_FILE, else by HERDR_PANE_ID. A report whose
    /// first line is not --- has no header and is saved as plain
    /// text.
    ///
    /// Header fields:
    ///
    /// status is required. It is checkpoint, completed, needs_input or
    /// blocked.
    ///
    /// summary holds one line.
    ///
    /// checks lists each check's cmd and exit. A completed report needs
    /// at least one check with exit 0.
    ///
    /// review holds a reviewer's verdict and commit. The verdict is
    /// approved, changes_requested or blocked. Quote commit because
    /// YAML reads a value made only of digits as a number.
    ///
    /// review.p0 and review.p1 hold the two counts from the reviewer.
    /// Each count defaults to 0 when left out. The counts are saved as
    /// given.
    ///
    /// follow_up_notes holds at most 3 notes on work outside the card.
    /// Each has a note and file, such as follow_up_notes: [{ note:
    /// "Uploads have no retry", file: src/upload.rs }]. They are saved
    /// for hub groom and are not put in the event.
    ///
    /// Other fields must use YAML the parser accepts. They stay in the
    /// file and are otherwise ignored.
    ///
    /// Output:
    ///
    /// report NAME written, N lines means the report was saved.
    ///
    /// follow-up notes saved for PROJECT: N is added for a report with
    /// notes. N counts the different notes in the report, so a note
    /// listed twice counts once.
    ///
    /// follow-up notes not saved: no card and no project is added in
    /// its place for a session with no card and no project.
    ///
    /// worktree not recorded: REASON is added when git fails. The
    /// report is still saved, and its event has no tree_hash.
    ///
    /// hub watch restarted is added when the run has a hub and no watch
    /// runs.
    ///
    /// hub watch did not restart: REASON is added when restarting the
    /// watch fails.
    ///
    /// Each saved report adds a report_recorded event to events.jsonl.
    /// The event includes the header's fields.
    ///
    /// With --raw, the event has no status, summary, checks or review.
    /// If a header fails its checks, --raw sends the same text as a
    /// plain report.
    ///
    /// When the command runs in a linked worktree, the event also
    /// includes these fields from git:
    ///
    /// files lists each file that differs from the merge base with the
    /// default branch. It includes uncommitted and untracked files. The
    /// default branch is the remote's HEAD, else local main, else
    /// master. No fetch runs.
    ///
    /// tree_hash is the hash of HEAD's tree. It is missing outside a
    /// linked worktree or when git fails. In either case files is empty
    /// and dirty is false. Neither value says anything about the
    /// worktree.
    ///
    /// dirty is true when uncommitted or untracked files exist.
    ///
    /// hub saves follow-up notes after the report and its event, in
    /// follow-ups.jsonl in ~/.local/state/pde/hub. Each note keeps its
    /// project and, when there is one, its card. The card is the key
    /// that starts the session's name, when the board holds that card,
    /// and the project is the card's. With no card, the project is the
    /// one whose repo in ~/.config/pde/hub-projects.toml is the main
    /// checkout of the command's folder. The same note on the same
    /// file, from the same card and project, is saved once, so a report
    /// sent again adds no line. A line of that file that is not JSON
    /// makes each later note save and hub groom run fail until someone
    /// fixes or removes the line.
    ///
    /// A complete report example is report-with-header.md in
    /// hub/tests/samples/. The event it makes is beside it, in
    /// report-with-header.event.json.
    ///
    /// Exit 1, "report NAME written, N lines, but follow-up notes not
    /// saved: REASON; send the report again once to save them": the
    /// notes cannot be saved, and nothing else is printed. The report
    /// and its event are saved. Sending the report again saves the
    /// notes and records the report a second time, as any report sent
    /// again does.
    ///
    /// Exit 3, "report header: FIELD: PROBLEM": the header fails its
    /// checks, such as an unknown status. Nothing is written. With
    /// --raw, the same text is sent as a plain report.
    ///
    /// Exit 3, "report header: ---: no closing line": the first line is
    /// --- and no closing --- line follows. A report starting with ---
    /// is always read as a header.
    ///
    /// Exit 3, "report header: yaml: PROBLEM": the header's YAML cannot
    /// be read.
    ///
    /// Exit 3, "empty report; nothing written": the report text is
    /// empty.
    ///
    /// Exit 3, "run this command in your own Herdr pane": the command
    /// is outside Herdr.
    ///
    /// Exit 3, "HERDR_PANE_ID names NAME, which runs another OpenCode
    /// session": no agent runs that session. The message names the
    /// pane's program, such as Pi, or no program when hub does not read
    /// its name.
    ///
    /// Exit 2, "no file FILE; hub report takes no name, so pass FILE or
    /// -": FILE is missing and has no slash, as in the old form hub
    /// report NAME.
    #[command(after_help = "Example: hub report /tmp/report.md")]
    Report(messages::report::ReportArgs),
    /// Print held messages (workers)
    ///
    /// Prints every message the hub holds for you and counts each as
    /// delivered, so hub next never sends it. A worker runs it before
    /// it writes its handoff.
    ///
    /// Output:
    ///
    /// no held messages for NAME means the hub holds none.
    ///
    /// N held messages for NAME means it holds some. A --- HH:MM line
    /// and the text of each message follow.
    #[command(after_help = "Example: hub inbox docs-fix")]
    Inbox(messages::inbox::InboxArgs),
    /// Wake me after a job (workers)
    ///
    /// A worker runs it before it ends its turn to wait on a long job.
    /// hub watch prods the worker once PID ends, FILE changes or the
    /// deadline passes. It returns at once. A new wait replaces the
    /// old one.
    ///
    /// While the wait is open, hub status lists the worker as kept,
    /// where it would otherwise list it as to-park or to-close. So
    /// hub clean leaves its tab open.
    ///
    /// Output:
    ///
    /// hub watch prods NAME once pid PID ends or at HH:MM; end your
    /// turn now means the wait was saved in waits/NAME.json.
    ///
    /// With --file, that line says PATH changes in place of pid PID
    /// ends.
    ///
    /// hub watch restarted and hub watch did not restart: REASON are
    /// added as hub report adds them.
    ///
    /// hub watch: your wait ended, since pid 4242 ended. Check the job
    /// and go on. is the later prod to NAME. It starts with "hub watch:
    /// ".
    ///
    /// While the wait is open, status shows NAME as STATE kept, WHY
    /// waits on a job.
    ///
    /// Exit 2 with an error: line unless exactly one of --pid and
    /// --file is given.
    #[command(after_help = "Example: hub wait docs-fix \\\n  --pid 4242 --deadline 30")]
    Wait(watch::wait::WaitArgs),
    /// Add a timed line to notes.md
    ///
    /// Adds TEXT to the run's notes.md as a line that starts with the
    /// local time. The first line of each day gets a date heading. A
    /// hub runs it to log what happened, such as a merge.
    ///
    /// Output:
    ///
    /// noted HHMM means the line - HHMM TEXT was added to notes.md,
    /// after the date heading on the day's first line.
    #[command(after_help = "Example: hub note \"merged #9\"")]
    Note(messages::note::NoteArgs),
    /// What waits on the user
    ///
    /// Prints the board line, reviews.md and each open question
    /// in full, so the user can answer without asking what a question
    /// was. Run it when the user asks what waits on them.
    ///
    /// board active 5 of 16, in-review 19 of 12; 2 questions: the first
    /// line. If the board cannot be read, the first line is board:
    /// REASON.
    ///
    /// blocked 2, oldest 8 days: follows the board line when cards are
    /// blocked. The brief then ends with the blocked-card list. The
    /// user need not act on that list.
    ///
    /// Each pending approval request, from any tool, gets a line,
    /// oldest first. For example: approval A0016cd 1h12m left merge
    /// #515, demo/app. The text after the time left comes from the
    /// request file's card object, as hub requests shows it. A request
    /// stops showing four hours after its last change. Requests in
    /// state needs a newer hub or unknown version do not show; see hub
    /// requests --help.
    ///
    /// requests: 2 files need a newer hub: counts files in needs a
    /// newer hub state that changed in the last four hours. Update hub
    /// to read them.
    ///
    /// The lines of reviews.md follow the request lines.
    ///
    /// Each open question gets a section beginning with Question KEY
    /// Q3, asked 2026-11-25: TITLE, where Q3 is the question's number
    /// on the card. An undated item says undated
    /// instead of a date. Its saved question lines follow.
    ///
    /// Check first: the user wrote in NAME TIME: appears under a title
    /// for each card session where someone typed a message on or after
    /// the question's date. hub send messages, watch prods, older From
    /// the hub and Your context is about messages, and the first prompt
    /// do not count. NAME is the Herdr name, or the session ID if Herdr
    /// does not list it.
    ///
    /// Nothing waits on the user. means no approval request, review or
    /// question waits.
    ///
    /// If the board line ends with questions unread, a questions:
    /// REASON section follows because card cannot list the questions.
    /// The brief does not then say that nothing waits.
    ///
    /// A pick has no section because its work continues without the
    /// user; hub picks lists it. A pick with a Held: line also has a
    /// section. A Pick: line that names no choice label leaves the item
    /// as a question.
    ///
    /// A session wait has no line here. Only hub waiting prints it.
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
    ///
    /// A session question, which hub ask --session saved, is open
    /// until hub answer ends it. New questions take numbers oldest
    /// first, by the day asked, then card key and card number, with
    /// undated ones last. New session questions come after them, in
    /// the order they were saved. Since a number stays with its
    /// question, a reply to an older message still names one
    /// question. --run is accepted and not used.
    ///
    /// The first line counts each wait once by kind, including held
    /// questions. For example: 5 wait on you: 1 approval, 2 questions,
    /// 2 tabs. With no waits, it says Nothing waits on you.
    ///
    /// A question starts with **Q3. TITLE (KEY, asked 2026-11-25)**,
    /// then its saved question lines. An undated question says undated
    /// instead of asked DATE.
    ///
    /// A session question names its session instead of KEY, as **Q4.
    /// TITLE (docs-fix, asked 2026-12-24)**. If that session is gone,
    /// the label says (docs-fix, session gone, asked 2026-12-24).
    ///
    /// A fault line includes the fixing command in brackets, such as !
    /// hub watcher stopped (hub watch start).
    ///
    /// An approval line looks like apv A1c57b6 pde #165 merge (3h12m
    /// left).
    ///
    /// A tab wait looks like tab docs-fix: review the plan (go
    /// docs-fix, 3h). A flag wait gives the saved reason from hub flag
    /// --why and its age in hours, minutes or days. A blocked session
    /// without a flag wait shows its newest pane line, or blocked,
    /// waits for you in its tab if that line cannot be read. A session
    /// with an open card question has no tab line; the question covers
    /// it.
    ///
    /// A tab line starts with ! when its flag wait was saved more than
    /// one day ago. A line ends in (session gone) instead of (go NAME)
    /// when Herdr lists no session by that name and none is parked
    /// there. If Herdr cannot list sessions, a session counts as gone
    /// only when the last mark pass saved it as gone. A parked record
    /// that cannot be opened does not count as gone; one that cannot be
    /// parsed does. A flag wait stays listed after its tab closes until
    /// hub unflag ends it.
    ///
    /// card DEMO-12: TITLE (DETAIL) is a card whose next step belongs
    /// to the user, such as a stalled card. A review line looks like
    /// rev DEMO-12 review PR #498.
    ///
    /// ref 3 proposals /qg is every waiting proposal, a rewrite or new
    /// card that hub groom suggested, as one row at the first
    /// proposal's place. A proposal keeps no time, so it shows no age
    /// and is never among the waits older than a day.
    ///
    /// Past Q9, Held: N questions, shown once Q1 to Q9 are answered.
    /// counts the remaining questions. Held session questions appear
    /// below it as - sq:12 (docs-fix) TITLE. They have no answer
    /// number; use the wait ID with hub answer --wait.
    ///
    /// After the final wait, Reply like Q3A. gives the first question's
    /// number. After the waits, 2 picks went ahead without you. counts
    /// picks, which continue without the user and appear under hub
    /// picks.
    ///
    /// A held pick appears as a question with one line combining its
    /// Pick: and Held: lines: Went ahead on A. Waits for you: PARTS. A
    /// question filed with hub ask --wait REASON also appears as a
    /// question, with Waits for you: REASON. and no Pick: line. hub
    /// board --json puts that same line first in the question's text.
    ///
    /// While the user is away, the output adds You are away since
    /// 17:51. Say "back" when you are back. after the waits and picks
    /// count. If the board cannot be read, it then adds Sessions could
    /// not be read: REASON. The list then contains only questions and
    /// saved session waits.
    ///
    /// Question numbers could not be saved: REASON is the only output
    /// when ~/.local/state/pde/questions.json cannot be locked, read or
    /// written. Questions could not be read: REASON is the only output
    /// when card cannot list questions; nothing changes.
    ///
    /// Session waits could not be read: REASON is the only output when
    /// session-waits.json in ~/.local/state/pde/hub/ cannot be read. No
    /// question numbers are given. This file is shared by every hub on
    /// the PC, so a wait saved by one hub appears in the next.
    ///
    /// Sidebar count not set: REASON is the last line when the sidebar
    /// row could not be labeled.
    ///
    /// With --json, the same list is one JSON line,
    /// {"waiting_count":N,"waits":[...]}. waiting_count is the list's
    /// length, and waits holds the fields that hub board --json gives
    /// each wait. Each proposal is its own wait there, with the ID
    /// proposal:ID. It still gives question numbers and sets the
    /// sidebar count.
    ///
    /// With --set-count N, it prints nothing or one Sidebar count not
    /// set: line. It reads no card and gives no question numbers.
    ///
    /// After the first line come faults, then approvals, then waits
    /// older than a day, oldest first. Remaining waits follow by kind,
    /// as questions, tabs, proposals, cards, then reviews. Each kind is
    /// oldest first. Question numbers and Reply like cover questions
    /// only. The sidebar count covers every wait.
    ///
    /// The front hub's sidebar row says hub busy, N for you or hub
    /// free, N for you, using the first line's count. With no waits, it
    /// says hub busy or hub free. While the user is away, it says hub
    /// free, away, 2 for you.
    #[command(after_help = "Example: hub waiting")]
    Waiting(decisions::waiting::WaitingArgs),
    /// List or change the rules
    ///
    /// Alone, prints the lines of rules.md, then the rules the user
    /// has not approved, under Unapproved, then a count of the live
    /// rules. add, change, end and import with no RUN ask the user
    /// first. A rule ends at the tag at its end, as the example below
    /// shows. A rule with no tag, or whose end cannot be checked, stays.
    ///
    /// The numbers count the live rules from 1 in the order of
    /// rules.md. Any change to the list can move them, so run hub
    /// rules again before you use a number. A card tag also ends its
    /// rule when the card is dropped.
    ///
    /// Output:
    ///
    /// A live rule prints with its number, a dot and its text, such as
    /// 2. keep app logs for a day. A rule is a line of rules.md that
    /// starts with - .
    ///
    /// Any other line of rules.md, such as a heading, prints as it is.
    /// A rule that ended is left out.
    ///
    /// N live rules, M ended: the count, after the lines of rules.md
    /// and the unapproved rules.
    ///
    /// unchecked, REASON: RULE: the rule's end could not be checked.
    /// This can happen when gh fails, the PR closed without a merge, or
    /// the tag is unknown. The rule stays live.
    ///
    /// moved N ended rules to rules-archive.md; M live rules left:
    /// prune moved the ended rules.
    ///
    /// prune exits 1 and moves no rule when it finds a link at
    /// rules-archive.md or rules.md.lock. It exits 2 and moves no rule
    /// when rules-approved.json is damaged.
    ///
    /// add and change exit 2 with a line that shows the right form
    /// when RULE starts with - or a space, or is empty, since hub
    /// writes the leading - itself.
    ///
    /// The live count leaves unapproved rules out. Those rules print
    /// after the other lines under Unapproved. Each keeps its - and has
    /// no number. The count and warnings follow them.
    ///
    /// rules-approved.json records approval by hash.
    /// rules-adopt-pending is present in hub folders created before
    /// rules needed approval. Until its date, rules without approval
    /// stay live and have numbers. The count is followed by a warning,
    /// such as 2 unapproved rules stay live through 2026-11-20; run hub
    /// rules import. After that date, they print under Unapproved. The
    /// warning says unapproved rules stopped counting after DATE; run
    /// hub rules import. If an unapproved rule exists and
    /// rules-adopt-pending is damaged, exit 2 says to delete that file,
    /// then run hub rules import.
    ///
    /// change and end first print the named rule as rule 2 is: keep app
    /// logs for a day. A number with no live rule exits 2 and gives the
    /// live-rule count. A non-number exits 2. Changing a rule to its
    /// current text exits 2.
    ///
    /// The user answers in a Herdr popup, on the phone, or in a
    /// terminal with pde-pr-approve. Its card shows the whole-line
    /// change to rules.md. After a yes, exactly those lines are
    /// written. See hub approval --help for the card details.
    ///
    /// Commands wait up to 90 seconds for an answer. Every nonzero exit
    /// prints a line starting with hub: .
    ///
    /// Exit 0 means the user said yes and the change was written. It
    /// prints approved; and the action, such as approved; added 1 line
    /// to rules.md. After change or end, it also says the rule numbers
    /// may have changed.
    ///
    /// Exit 1 means the approval program is missing, lacks a rules
    /// adapter, failed, stopped, or returned no result. No answer was
    /// read. Follow the printed instruction, usually pde-installer
    /// install, then run the same command again.
    ///
    /// Exit 2 means the change was refused without asking the user. Fix
    /// the problem named in the output.
    ///
    /// Exit 3 means the user has not answered. The change is written
    /// after the user says yes. Run the same command later to read the
    /// answer. If no popup or phone question reached the user, tell
    /// them the command printed in the output.
    ///
    /// Exit 4 means the user said no. No rule changed. Rerun only if
    /// the user asks for the change.
    ///
    /// Exit 5 means the user said yes, but the write failed without
    /// changing a file. For example, rules.md may have changed after
    /// the question. Read the current rules with hub rules, then run
    /// the command with --retry to ask again.
    ///
    /// Exit 6 means the write was cut off. rules.md and
    /// rules-archive.md may be partly changed, and a rule hash may be
    /// missing from rules-approved.json. Ask the user to check both
    /// rule files by hand. Then run hub rules import without RUN to ask
    /// about each rule without a hash.
    ///
    /// The exit 3 line always gives pde-pr-approve ID, the terminal
    /// command for answering. The hub cannot tell if its popup or phone
    /// question reached the user. Only the user runs that command.
    ///
    /// A rerun is the same command, with the same N and RULE, from the
    /// same agent, before it reads the answer. It asks nothing new. It
    /// reads the first answer and names the rule from that question,
    /// even if the first run was killed. If N now names another rule,
    /// the rerun says so before the answer.
    ///
    /// After exit 0, 2, 4 or 6, or four hours after the question, the
    /// same command asks a new question and looks up N again. The same
    /// is true for another agent when the hub can find each agent's
    /// Herdr name, and after exit 5 when the output says the rule is no
    /// longer in rules.md. Unread questions stay in rules-waiting.json
    /// in the run folder.
    ///
    /// After exit 5, --retry asks again about the same lines even if N
    /// now names another rule. Without --retry, the command exits 5
    /// again. With --retry, it exits 2 if the rule is no longer in
    /// rules.md or if no earlier question from that command is kept.
    ///
    /// The command exits 2 without asking when RULE or rule N contains
    /// a character outside U+0020 to U+007E, such as a tab or non-ASCII
    /// letter, or ends in a space. It also refuses RULE already in
    /// rules.md, whether live, ended but not pruned, or unapproved. For
    /// an unapproved rule, the output says to run hub rules import. It
    /// refuses a duplicate line for rule N. The run folder must be a
    /// herdr-hub.* folder directly inside ~/.local/state. Its name
    /// cannot exceed 28 characters or contain a character outside
    /// U+0020 to U+007E. The command refuses links at rules.md,
    /// rules-archive.md, rules.md.lock, rules-waiting.json,
    /// rules-approved.json or rules-adopt-pending. It also refuses
    /// damaged rules-waiting.json, rules-approved.json or
    /// rules-adopt-pending.
    ///
    /// An approved add or change records the new line's hash in
    /// rules-approved.json. An approved change or end removes the old
    /// line's hash.
    ///
    /// hub rules import without RUN can also ask about ended rules that
    /// have not been pruned. Its card puts two spaces before each line.
    /// Approval changes no line in rules.md; it removes
    /// rules-adopt-pending because the hashes now keep those rules
    /// live. It uses the same exits, rerun behavior and --retry rules
    /// above. Exit 0 prints approved; recorded the approval of N lines
    /// of rules.md. It exits 2 without asking if every rule already has
    /// a hash, rules-approved.json is damaged, or a rule is refused by
    /// the rules above.
    ///
    /// hub rules import RUN copies approved live rules from an old
    /// hub's run folder and does not ask. A RUN that is not a whole
    /// path is read from the command's current folder, not from --run.
    /// It appends each live line in RUN's rules.md whose hash is in
    /// RUN's rules-approved.json to this run's rules.md, and records
    /// its hash. It prints copied N rules that the user approved in
    /// RUN; the user was not asked, then one line for each reason it
    /// left rules out.
    ///
    /// left out N rules, already held here with an approval: no action
    /// is needed.
    ///
    /// left out N rules, not approved there: to keep one, run hub rules
    /// add with its text, which asks the user. If this run's rules.md
    /// already has the line, run hub rules import without RUN.
    ///
    /// left out N rules, ended there: no action is needed.
    ///
    /// left out N rules, ended or changed by the user in this run:
    /// rules-archive.md here holds each line. To restore one, run hub
    /// rules add with its text. When rules.md has the line again, run
    /// hub rules import without RUN.
    ///
    /// A rule deleted by hand from this run's rules.md is copied again.
    /// Only rules-archive.md records that the user removed a rule. hub
    /// rules import RUN exits 2 and copies nothing if RUN or this run
    /// folder is refused by the rules above, either run's
    /// rules-approved.json is damaged, or --retry is used.
    #[command(after_help = "Example: hub rules end 2

End tags, a date the rule holds through,
a merge, a done card, or never
(until: 2026-11-25)
(until: pr owner/name#39 merged)
(until: card DEMO-KB-007 done)
(until: never)")]
    Rules(decisions::rules::RulesArgs),
    /// Check or write an approval
    ///
    /// The adapter that request, pdev's approval program, starts for a
    /// change to rules.md or the start of an auto run. hub rules add,
    /// change, end and import, and hub auto approve, file such a
    /// request, so no person or agent types this command. With
    /// prepare, it checks the request, which arrives as JSON on
    /// standard input, and builds the card the user reads. With run,
    /// it writes the change after the user's yes. The registry file
    /// hub-rules.json in ~/.config/pde/approval-adapters.d/ names hub
    /// as the adapter of both, as
    /// pdev/docs/reference/adapter-registry.md says. Hub picks the
    /// adapter by the call's action. The rules actions come first, and
    /// the action start-auto-run follows at the end.
    ///
    /// The rules commands send the change on standard input, so no request
    /// file stays in the run folder. pdev starts hub approval prepare
    /// to check the change and build the card, asks the user, then
    /// starts hub approval run once after a yes. prepare checks each
    /// input the same way, whoever filed it.
    ///
    /// The card:
    ///
    /// Label: Hub.
    ///
    /// Action: the action in words, such as add rules.
    ///
    /// Place: FOLDER/rules.md, where FOLDER is the run folder's name.
    ///
    /// Full text: starts with rules.md in DIR, the run folder's whole
    /// path, then shows the change as a diff with each line whole: -
    /// before a removed line, + before an added line and two spaces
    /// before an adopted line.
    ///
    /// Preview in the popup: the same diff in rows of at most 37
    /// characters. A row that goes on with the line of the row above
    /// starts with .. (two dots and a space). The preview holds three
    /// rows. When the diff needs more, the third row reads (N more
    /// rows; v shows all).
    ///
    /// Subject: a change of one line of at most 37 characters has that
    /// line as its subject and is asked on the phone. Any other change
    /// has a count as its subject, such as 2 new lines, and is answered
    /// in the Herdr popup or a terminal.
    ///
    /// pdev sends prepare an action, a JSON object with lists of whole
    /// lines, and the folder where the change was filed. That folder
    /// must be the hub's run folder.
    ///
    /// add-rules takes the add list and appends its lines to rules.md.
    ///
    /// change-rules takes remove and add lists. It moves removed lines
    /// to rules-archive.md and appends added lines.
    ///
    /// end-rules takes the remove list and moves its lines to
    /// rules-archive.md.
    ///
    /// adopt-rules takes the adopt list and records each line's hash
    /// without writing a line. Only hub rules import files this action.
    ///
    /// The object may also contain ask, a token the commands make for
    /// each new question. request uses it to return the same bytes with
    /// a saved result for four hours. The token is not on the card or
    /// payload, and is not written to a file.
    ///
    /// prepare only reads files. It builds the card and the payload
    /// from the same lines, and refuses input it cannot show in full.
    /// pdev then saves nothing and asks nothing. It refuses the exit 2
    /// cases listed under hub rules --help, except damaged
    /// rules-waiting.json, which only those commands read. It also
    /// refuses an unknown action or lists that do not fit the action.
    /// It refuses input that is not one JSON object, has extra keys,
    /// duplicate keys, or a list value that is not a text list. Each
    /// line must start with - ; an empty line or heading is not a rule.
    /// A list cannot repeat a line. Each remove or adopt line must be
    /// in rules.md.
    ///
    /// prepare resolves links and .. in the folder path. The card and
    /// payload use the resolved path, so the card names the folder that
    /// run writes to. The path before the run folder name can contain
    /// any character, including non-ASCII characters.
    ///
    /// run does not follow links at rules-archive.md, rules.md.lock, or
    /// the temporary file used to write rules.md. A link added at
    /// either of the first two paths after checks stops the run.
    ///
    /// run repeats every check from prepare and then writes only the
    /// payload. After writing, it records the hash of each add and
    /// adopt line in rules-approved.json and removes the hash of each
    /// remove line. Its reply names the action: approved; added N lines
    /// to rules.md, approved; replaced N lines in rules.md, approved;
    /// moved N lines to rules-archive.md, or approved; recorded the
    /// approval of N lines of rules.md.
    ///
    /// For run, a nonzero exit with unchanged and a reason from prepare
    /// means the action, line form, folder or one of the files
    /// rules.md, rules-archive.md, rules.md.lock, rules-approved.json
    /// and rules-adopt-pending was refused. Nothing was written. If the reason names two paths, the
    /// resolved folder differs from the payload folder. If it says
    /// rules.md changed after the user was asked; ask again, that file
    /// now lacks a remove or adopt line, repeats one, or already has an
    /// add line. Nothing was written. A nonzero exit with unchanged
    /// also means the payload did not come from prepare, such as when
    /// it is a list, or rules-approved.json is damaged. Nothing was
    /// written.
    ///
    /// Exit 0 prints one JSON reply to standard output. Either step
    /// read its call. pdev/docs/reference/request-command.md lists the
    /// fields of each call and reply.
    ///
    /// Exit 2 prints no reply. The standard-input call is not pdev's
    /// JSON or its protocol is not 1.
    ///
    /// hub auto approve files an auto run under the tool hub-rules, with
    /// the action start-auto-run. Its request file is one JSON object
    /// with run_md, the whole text of run.md, and asked, the time of
    /// the ask. request answers the same bytes with a saved result for
    /// 4 hours, so the time makes each new ask a new request.
    ///
    /// For that action, prepare refuses a folder that is no herdr-hub.*
    /// folder right in ~/.local/state, a run folder that holds
    /// approved.md, a run_md that is not the text of the folder's
    /// run.md, and a run.md with no # Auto run N title, no Run tier:
    /// line that names T1, T2 or T3, or no card under ## Run. It does
    /// not read the board, since card list can take longer than the 15
    /// seconds pdev gives prepare. hub auto approve checks the cards'
    /// stages before it files the request.
    ///
    /// The card has the label Hub, the action start auto run and the
    /// run's number as its target. It has no place, since the number
    /// names the run. Its subject holds the tier, the count and the key
    /// of each card under ## Run, such as T1, 2 cards: DEMO-007,
    /// DEMO-011, and is asked on the phone. The popup's preview shows
    /// one row for each card, cut to 37 characters with ... at its end.
    /// The preview holds four rows. When the run has more cards, the
    /// fourth row reads (N more cards; v shows all). The full text is
    /// run.md in DIR, then run.md whole.
    ///
    /// run repeats every check of prepare. It then writes approved.md,
    /// which holds # Auto run N approved, an Approved: line with the
    /// time, an Approval request: line with the request's ID, and the
    /// text of run.md. It replies approved run N: K cards. When a check
    /// fails, it writes nothing and replies with a nonzero exit and
    /// unchanged.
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
    ///
    /// A card can hold several open questions. FILE may end with a
    /// Depends on line. hub board --json gives the question's parts
    /// without that line. The herdr-hub skill shows a whole file under
    /// Questions for the user.
    ///
    /// The output says KEY asks 'TITLE' when the question is the card's
    /// last Open Questions item, with the next card number and today's
    /// date. With --wait REASON, whether the user is here or away, it
    /// adds Held: REASON under the title. This keeps the reason on the
    /// card, so hub away does not list the question and hub picks add
    /// refuses it.
    ///
    /// The output says KEY asks 'TITLE', and goes on with pick A when
    /// the question is a pick, either with --pick or while the user is
    /// away without --wait. It adds Pick: A under the title. A must
    /// match the exact case of the choice label that starts the
    /// Recommended: line. The label must be followed by a comma,
    /// period, colon, ), or the end of the line.
    ///
    /// When a question becomes a pick because the user is away, without
    /// --pick, two more lines say The user is away, so the work goes
    /// and on with A until the user answers.
    ///
    /// While away, without --pick or --wait, a Recommended: line that
    /// names no single choice produces The user is away, but this
    /// waits. and Recommended: names no single choice. The question
    /// waits.
    ///
    /// With --wait while away, two more lines say The user is away, but
    /// this waits, as and it asks about a merge. The second line names
    /// the reason, such as a merge for merge. Each line added while
    /// away fits a 37-column phone card. With --pick, no lines are
    /// added.
    ///
    /// With --session, the output looks like NAME asks 'TITLE' (wait
    /// sq:7). The wait ID is stored in session-waits.json in
    /// ~/.local/state/pde/hub/. Marks not synced: REASON may be the
    /// last line if marks could not be set. The command still exits 0.
    ///
    /// Exit 3 says the question must start with a ## title line if FILE
    /// has no title. The card is unchanged.
    ///
    /// Exit 3 says question 'TITLE': PROBLEMS if FILE lacks the
    /// question, two or more - choices, Recommended:, or If no reply:.
    /// The card is unchanged.
    ///
    /// Exit 3 names the stage if the card is draft, done or dropped.
    /// Only todo, active, in-review and blocked cards can hold
    /// questions. The card is unchanged.
    ///
    /// Exit 3 says KEY already asks 'TITLE' as QN if an open question
    /// on the card has the same title. The card is unchanged.
    ///
    /// Exit 3 says question 'TITLE': has a Pick: or Held: line; remove
    /// it and pass --pick to make a pick if FILE already has either
    /// line.
    ///
    /// With --pick, exit 3 says question 'TITLE': the Recommended: line
    /// names no single choice, so it cannot be a pick; ask it without
    /// --pick unless that line starts with a choice label as described
    /// above.
    ///
    /// With both --pick and --wait, exit 2 prints an error: line. The
    /// card is unchanged.
    ///
    /// With --pick while the user is here, exit 3 says The user is
    /// here: ask a plain question. Picks are for auto runs and for
    /// while the user is away. This applies when KEY is not on a live
    /// auto run. An unreadable away.json counts as here. A run whose
    /// events.jsonl cannot be read does not count as live. The card is
    /// unchanged.
    ///
    /// With --pick while the user is here, exit 1 prints a hub: line
    /// with the reason if Herdr cannot list agents, or the runs folder
    /// or a run's approved.md cannot be read. The card is unchanged.
    ///
    /// With --session, exit 3 says question lacks choices or a
    /// recommendation: PROBLEMS if FILE lacks a required part, as for a
    /// card. It checks FILE as for a card but does not check a card
    /// stage. It saves no question.
    ///
    /// With --session, exit 3 says no such session: NAME if Herdr lists
    /// no such session. It saves no question.
    ///
    /// With --session, exit 3 says NAME already asks 'TITLE' as sq:7 if
    /// that session already has an open question with the same title.
    /// It saves no question.
    ///
    /// With --session and --pick, exit 2 prints an error: line. It
    /// saves no question.
    ///
    /// With --session and a KEY too, exit 2 says hub ask takes KEY
    /// FILE, or --session NAME FILE. It saves no question.
    ///
    /// With --session, exit 1 prints a hub: line with the reason if
    /// Herdr cannot list its sessions, or session-waits.json cannot be
    /// read or written. An unreadable file is never replaced. It saves
    /// no question.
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
    ///
    /// A held pick is answered by the Q number hub waiting shows. In
    /// KEY Q3 ANSWER, the number may be 3, Q3 or q3, and the command
    /// needs no Herdr pane.
    ///
    /// The echo for hub answer Q2 ANSWER looks like Q2 (DEMO-102) Old
    /// logs: delete them? -> A: delete them each night. A bare choice
    /// label, such as A, is shown with its choice text.
    ///
    /// For a session question, the echo names the session instead of
    /// the card, for example Q2 (docs-fix) Deploy tonight? -> A: Deploy
    /// from the branch. Its wait ends as it does with --wait.
    ///
    /// For a pick, the echo ends with (same as the pick), (differs from
    /// the pick, A) or (the pick was A). The second ending means
    /// another choice; the third means another answer, such as B, but
    /// test first. This tells the hub whether the work must change.
    ///
    /// hub answer KEY N ANSWER prints KEY Q3 answered 'TITLE': ANSWER
    /// after moving the item to Decisions.
    ///
    /// hub answer --wait ID ANSWER prints sq:7 (docs-fix) Deploy
    /// tonight? -> A. It adds the answer to session-waits-log.jsonl,
    /// beside session-waits.json, and removes the wait.
    ///
    /// hub answer --wait ID --drop REASON prints sq:7 (docs-fix) Deploy
    /// tonight? dropped: REASON. It logs the reason and ends the
    /// question without an answer.
    ///
    /// With --wait, Marks not synced: REASON may be the last line if
    /// marks could not be set as hub flag sets them. The command still
    /// exits 0.
    ///
    /// For hub answer KEY N ANSWER, Decisions gets the question number
    /// and date, such as Q3 asked 2026-11-25: TITLE, or Q3: TITLE for
    /// an undated item. Its question lines follow, then Answer: ANSWER.
    /// Open Questions loses the item. card logs its removal as done by
    /// hub.
    ///
    /// Exit 3 prints a hub: line with the reason if no question has
    /// number Q2, or its card or session-waits.json no longer has it
    /// open under the title the user saw. Nothing changes.
    ///
    /// Exit 3 prints a hub: line with the reason if no pick has number
    /// P2, its card no longer has it open, or it now waits on the user
    /// as a question or held pick. Nothing changes.
    ///
    /// Exit 3 says the answer must be one line of text if ANSWER is
    /// empty or contains a line break. Nothing changes.
    ///
    /// Exit 3 says KEY has no open question QN if the card has no such
    /// open item. Nothing changes.
    ///
    /// If the second read or removal fails, or QN changed after the hub
    /// read the card, an error says the answer was added. The question
    /// stays open. A hand edit can give a hand-typed item a new number.
    /// Find its number with card show KEY, then run card edit KEY "Open
    /// Questions" Q4 --remove, replacing Q4 with that number. Do not
    /// run hub answer for it again; that would add a second answer.
    ///
    /// With --wait, exit 3 says ID is not a session question; end a
    /// flag with hub unflag <name> --why if ID does not start with sq:.
    /// Nothing changes.
    ///
    /// With --wait, exit 3 says no session question ID waits; run hub
    /// waiting for the open ones if no wait has that ID. Nothing
    /// changes.
    ///
    /// With --wait, exit 3 says the answer must be one line of text or
    /// the drop reason must be one line of text if the value is blank
    /// or contains a line break. Nothing changes.
    ///
    /// With --wait, exit 2 says hub answer --wait ID takes ANSWER, or
    /// --drop REASON if both or neither argument is given.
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
    ///
    /// No hub command adds a Held line to a pick; card edit or a hand
    /// edit does.
    ///
    /// The first line counts picks that went ahead without the user,
    /// such as 2 picks went ahead without you. Held picks are omitted
    /// because hub waiting lists them.
    ///
    /// Each pick starts with **P1. TITLE (KEY, asked 2026-12-14)**,
    /// then a Went ahead on A. line and the question. If a hub changed
    /// the pick, the line instead says Went ahead on B. A hub changed
    /// the pick from A.
    ///
    /// The list ends with Reply like P1B to change one, or P1A to keep
    /// it. With no picks, the only line is No pick went ahead without
    /// you.
    ///
    /// Past P9, Not shown: N picks, shown once P1 to P9 are answered.
    /// counts the remaining picks.
    ///
    /// Picks could not be read: REASON is the only line if the cards
    /// cannot be read. Pick numbers could not be saved: REASON is the
    /// only line if ~/.local/state/pde/picks.json cannot be locked,
    /// read or written. This file keeps P1 to P9 as hub waiting keeps Q
    /// numbers.
    ///
    /// hub picks add KEY Q3 makes an open question a pick using the
    /// choice label at the start of its Recommended: line. It prints
    /// KEY Q3 'TITLE' goes on with pick A.
    ///
    /// hub picks change KEY Q3 B REASON puts Pick: B under the pick's
    /// title and prints KEY Q3 'TITLE' now goes on with pick B, changed
    /// from A. It also adds pick-changed: Q3 from A to B by NAME:
    /// REASON to the card's Log. NAME is the caller's Herdr name.
    ///
    /// For add, exit 3 prints a hub: line with the reason if the card
    /// has no open Q3, the item already has a Pick: line, or the
    /// Recommended: line names no single choice. Nothing changes.
    ///
    /// For add, exit 3 says KEY Q3 waits for the user: REASON. It
    /// cannot be a pick. if the item has a Held: line, as hub ask
    /// --wait adds. Nothing changes.
    ///
    /// For add while the user is here and the card is not on a live
    /// auto run, the command has the same result as hub ask --pick; see
    /// hub ask --help.
    ///
    /// For change, exit 3 prints a hub: line with the reason if it is
    /// run outside a named Herdr pane, or REASON is empty or contains a
    /// line break. Nothing changes.
    ///
    /// For change, exit 3 prints a hub: line with the reason if the
    /// card has no open Q3, Q3 is not a pick, B is already the pick, or
    /// B is not an exact choice label. Nothing changes.
    ///
    /// For change, exit 3 says KEY is on no live auto run's list: only
    /// an auto hub changes a pick. if no run whose hub Herdr lists has
    /// KEY under ## Run in approved.md. This applies whether the user
    /// is here or away. Nothing changes.
    ///
    /// For change, exit 1 prints a hub: line with the reason if Herdr
    /// cannot list agents, or the runs folder or a run's approved.md
    /// cannot be read.
    ///
    /// For change, exit 1 also prints a hub: line with the reason if it
    /// added the Pick: line but failed to add the Log note.
    #[command(after_help = "Example: hub picks")]
    Picks(decisions::picks::PicksArgs),
    /// Suggest cards and changes
    ///
    /// Starts the groomer, a model session given only tools that read,
    /// on the goal notes and draft cards of one project, or of each
    /// project that lists goals when --project is left out. It saves at
    /// most 3 of its suggestions in all as proposals for the user to
    /// decide, and changes no card. A suggestion that breaks a proposal
    /// rule is not saved. It refuses while 5 proposals wait, before any
    /// model runs. Before it counts them, it removes each stale
    /// proposal, one whose draft changed or left the draft stage. Run it
    /// with --dry-run to see what it would save. hub proposal lists the
    /// proposals and runs the user's decision on each.
    ///
    /// With no --project, it grooms the project with the fewest waiting
    /// proposals first, and ties go by name. The projects share one
    /// allowance, so a run still saves at most 3. A project that fails
    /// leaves the others to go on. The groom job of hub watch runs it
    /// this way.
    ///
    /// Each project's groomer also gets the project's follow-up notes
    /// that hub report saved and no run has consumed. A project's groom
    /// that finishes marks them consumed after its last save. A dry run
    /// marks none. A note saved while the groomer works waits for the
    /// next run.
    ///
    /// The groomer may use only read, glob and skill. It may read any
    /// file this user can read, except .env files, and the model's
    /// provider gets what it reads. An inherited
    /// OPENCODE_CONFIG_CONTENT cannot replace these rules, but an allow
    /// rule in OpenCode's system config, or on an agent, still wins.
    ///
    /// Each saved proposal prints saved ID KIND CARD: TITLE, such as
    /// saved 3f9a... refinement DEMO-KB-007: Retry failed uploads. KIND
    /// is refinement or new_card, and CARD is new for a new card. Each
    /// proposal is saved as ID.json in ~/.local/state/pde/hub/proposals.
    ///
    /// With --dry-run, would save KIND CARD: TITLE takes the place of
    /// saved, and the proposal's text follows, indented two spaces.
    ///
    /// refused item 2: RULE says item 2 of the groomer's reply broke
    /// the proposal rule RULE, so it is not saved.
    ///
    /// proposal.target is broken by an item that changes a card that is
    /// no draft of the project, a draft that changed since the groomer
    /// read it, or a draft that a waiting proposal or an earlier
    /// passing item already changes. A new card that names a card or a
    /// hash breaks it too.
    ///
    /// proposal.fields is broken by an item that lacks a title, a
    /// Context, a criterion, a check or evidence, or is not the shape
    /// asked for.
    ///
    /// proposal.title is broken by a new card with the title of a card
    /// that exists, of a waiting new card, or of an earlier new card
    /// that broke no proposal rule.
    ///
    /// proposal.declined is broken by an item the user declined under
    /// the same goals.
    ///
    /// With no --project, Demo: heads the lines of each project that
    /// did not fail, and its lines follow, indented two spaces.
    ///
    /// With no --project, skipped Demo: no proposals left this run is
    /// the line of each project after the run's allowance is used up.
    /// Its groomer does not start.
    ///
    /// With no --project, no project lists goals is the only line when
    /// no row lists goals. It exits 0.
    ///
    /// Exit 3 says 5 proposals wait if 5 proposals wait. No model runs.
    ///
    /// Exit 3 says Demo lists no goals if the row --project names has
    /// no goals. No model runs.
    ///
    /// Exit 3 says project not mapped: add [project.Demo] to FILE if
    /// the projects file has no row for the project. No model runs.
    ///
    /// Exit 3 prints a hub: line with the reason if the groomer fails,
    /// or twice gives a reply that is not the JSON it was asked for.
    /// Nothing is saved.
    ///
    /// Exit 1 prints a hub: line with the reason if card, the projects
    /// file, a goal note, the routing script, the proposal folder or
    /// follow-ups.jsonl fails.
    ///
    /// Exit 1 prints LINES, but REASON if the proposals were saved and
    /// the notes cannot be marked consumed. LINES are the run's saved
    /// and refused lines joined by "; ", or no proposal saved when there
    /// are none. The next run gives the groomer the notes again.
    ///
    /// Exit 3 prints hub: DONE, but Demo: REASON if, with no --project,
    /// a project failed, such as when its groomer, card or a goal note
    /// fails. This exits 3 even for a failure that gives exit 1 above.
    /// DONE is the other projects' lines, and each other failed project
    /// adds a NAME: REASON line. When no project has lines, the line is
    /// hub: Demo: REASON.
    #[command(after_help = "Example: hub groom --project Demo \\\n  --dry-run")]
    Groom(decisions::groom::GroomArgs),
    /// Read or decide a proposal
    ///
    /// A proposal is a rewrite of a draft card, or a new card, that
    /// hub groom saved for the user to decide. list prints the waiting
    /// ones. accept writes one to its card, edit replaces its text
    /// from a file and decline drops it with a reason. Only the user
    /// accepts, in /qg or by typing the command, since an accept
    /// writes a card's criteria.
    ///
    /// hub proposal list starts each waiting proposal's block with a
    /// line such as 0a1b DEMO-12 Retry failed uploads, which gives the
    /// proposal's ID, the card key and the title. A new card has
    /// [NEW CARD] in place of the key.
    /// The card text follows. It has a front matter line with the
    /// title, the Context section, the Acceptance Criteria section with
    /// one checkbox line per criterion, and the checks under the
    /// Appendix section. With no waiting proposal, it prints no waiting
    /// proposals.
    ///
    /// With --json, list prints the list that /qg reads as JSON. Each
    /// entry has the proposal's fields, text, the card text above, and
    /// draft, the card's present Context and criteria, or null for a
    /// new card or a card hub cannot read.
    ///
    /// accept ID prints DEMO-12 rewritten and kept as a draft when it
    /// replaced the draft's Context and Acceptance Criteria with the
    /// proposal's in one card set --from write and removed the
    /// proposal. It writes only those two sections, so the card keeps
    /// its title, and the proposal's checks and evidence are not
    /// written. With --to-todo it then moves the card to todo and
    /// prints DEMO-12 rewritten and moved to todo.
    ///
    /// accept of a suggested new card makes it as a draft with card new
    /// --by hub and prints DEMO-13 made as a draft. When an earlier
    /// accept made the card but did not remove the proposal, such as
    /// after a crash, it runs no card new and prints DEMO-13 was
    /// already made; proposal removed.
    ///
    /// edit ID FILE prints proposal ID edited when it replaced the
    /// proposal's title, Context, criteria and checks with FILE's,
    /// written in the layout of the card text. The evidence stays. A
    /// rewrite of a card keeps the card's title, so rename the card
    /// with card set KEY title.
    ///
    /// decline ID --reason "TEXT" prints proposal ID declined when it
    /// removed the proposal and saved the reason, so hub groom does not
    /// suggest it again under the same goals. It changes no card.
    ///
    /// For accept, exit 3 says card changed since the proposal if the
    /// card was edited since the proposal was made, or is no longer a
    /// draft. The proposal is then marked stale and no card is written.
    /// A decline still takes a stale proposal and saves its reason. An
    /// edit saves its text, but the proposal stays stale, hidden from
    /// the list, and accept still refuses it.
    ///
    /// For accept --to-todo on a new card, exit 3 says a new card stays
    /// a draft; accept it without --to-todo. Nothing is written.
    ///
    /// For accept, exit 3 says proposal ID names no card if a suggested
    /// rewrite holds no card key. Nothing is written.
    ///
    /// Exit 3 says no proposal ID if no proposal has that ID.
    ///
    /// For accept, edit and decline, exit 3 says hub groom is saving
    /// proposals; try again while hub groom runs. Nothing is changed,
    /// so run it again.
    ///
    /// For edit, exit 3 says the file needs a title, a Context and
    /// Acceptance Criteria if FILE lacks one of them. The proposal
    /// stays as it was.
    ///
    /// For edit, exit 3 says hub would drop this line of the file: LINE
    /// if FILE has a line above the Context heading other than the
    /// title line and the --- lines, a section other than Context,
    /// Acceptance Criteria and Appendix, text before the first item of
    /// a list, or an Appendix part other than Agent Notes on Acceptance
    /// Criteria. The proposal stays as it was.
    ///
    /// For edit, exit 3 says a rewrite keeps the card's title; use card
    /// set KEY title if FILE gives a rewrite of a card a new title. The
    /// proposal stays as it was.
    ///
    /// For decline, exit 2 says decline needs a reason, as --reason
    /// "..." if the reason is empty.
    ///
    /// For accept --to-todo, exit 1 says hub: DEMO-12 rewritten and
    /// kept as a draft, but REASON if the move to todo failed after
    /// the write.
    ///
    /// Exit 1 prints a hub: line with the reason if card, FILE or the
    /// proposal folder fails. An exit 1 can also come after the card
    /// was rewritten, such as when the log line cannot be written. The
    /// proposal then still waits. The next accept refuses it as changed
    /// and marks it stale, and the next hub groom removes it.
    ///
    /// Each accept, edit and decline, and each accept refused as stale,
    /// adds a line with the session that ran it to
    /// session-waits-log.jsonl in ~/.local/state/pde/hub/. An accept
    /// from /qg is logged under the hub session's name, since /qg runs
    /// in that session's pane.
    #[command(after_help = "Example: hub proposal list")]
    Proposal(decisions::proposal::ProposalArgs),
    /// Save that the user is away
    ///
    /// Saves the away state for every hub on this machine and prints
    /// the time it started. While away, hub ask files a question as a
    /// pick, so the work goes on with the recommended choice. It then
    /// lists each open question that can become a pick with hub picks
    /// add. Run it only when the user says they are away.
    ///
    /// Output:
    ///
    /// Already away since TIME: the first away time is kept.
    ///
    /// If away.json cannot be read, hub replaces it and adds that
    /// earlier away periods are lost.
    ///
    /// The list starts with Questions that can go on as picks:. It has
    /// one line for each open question with no Held: line and a
    /// Recommended: line naming one choice. Each line gives its key,
    /// question number, question text and recommended pick. With no
    /// such question, no list follows.
    ///
    /// For each listed question that need not wait, run hub picks add
    /// KEY Q<n>. These are the two lines that end the list.
    ///
    /// Open questions could not be read: REASON replaces the list when
    /// the cards cannot be read. The command still exits 0.
    ///
    /// The first front hub's sidebar row gains away. If that hub is
    /// flagged, the row says needs you, away. The first front hub is
    /// the hub first in the go-to list, as hub waiting labels it.
    ///
    /// Sidebar not set: REASON is the last line if the sidebar label
    /// write fails. The command still exits 0.
    ///
    /// Exit 1, a hub: line with the reason: away.json cannot be
    /// written.
    #[command(after_help = "Example: hub away")]
    Away(presence::away::AwayArgs),
    /// Save that the user is back
    ///
    /// Saves that the user is here and prints the picks that went ahead
    /// without the user, as hub picks does. Run it only when the user
    /// says they are back.
    ///
    /// Output:
    ///
    /// The user is here. prints when the user is already here or
    /// away.json cannot be read. Nothing is written in either case.
    ///
    /// The ended away period is saved in away.json. The file keeps the
    /// 60 newest ended periods.
    ///
    /// The first front hub's sidebar row loses away. Sidebar not set:
    /// REASON is the last line if that label write fails.
    ///
    /// Exit 1, a hub: line with the reason: away.json cannot be
    /// written.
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
    ///
    /// Subagent sessions are left out because their parent agent
    /// types their later prompts. Older hub and watch messages, which
    /// start "From the hub" or "Your context is about", are left out
    /// too. hub brief uses the same rule for its "Check first" line.
    /// Pi's sessions come from ~/.pi/agent/sessions, and a session
    /// file not changed since TIME is skipped. Sessions on another PC
    /// are not read.
    ///
    /// Output:
    ///
    /// Each message has one line: local time, session ID and text. A Pi
    /// session's ID is its session file path. Message line breaks print
    /// as spaces.
    ///
    /// The only line when there are no messages is The user typed
    /// nothing since TIME.
    ///
    /// Exit 2, 'TIME' is not a date such as 2026-12-16 or
    /// 2026-12-16T09:00: TIME is neither a local date nor a local date
    /// and time.
    ///
    /// Exit 1, a hub: line with the reason: the OpenCode database or
    /// Pi's sessions folder cannot be read.
    #[command(after_help = "Example: hub typed --since 2026-12-16")]
    Typed(history::typed::TypedArgs),
    /// Count last week's messages
    ///
    /// Prints the median messages a day, share of half-hours with a
    /// message and longest gap over last week's days with 20 or more of
    /// the messages `hub typed` prints. Each number has its baseline
    /// beside it when ~/.config/hub/week-baselines sets one. A timer
    /// runs `hub week --send` on Mondays at 09:00.
    ///
    /// It reads only this machine's sessions.
    ///
    /// Output:
    ///
    /// The heading Median of N active days: gives the number of active
    /// days. An active day has at least 20 messages printed by hub
    /// typed. The median covers last week's active days, Monday through
    /// Sunday in local time.
    ///
    /// The line N messages a day gives the active-day message count.
    /// The line N% of half-hours active gives the share of half-hours
    /// with a message, from the day's first message to its last. The
    /// line Longest gap N min gives the longest time between messages
    /// on an active day.
    ///
    /// Without a baselines file, the three number lines have no (base
    /// ...) part. The file is $XDG_CONFIG_HOME/hub/week-baselines, or
    /// ~/.config/hub/week-baselines when XDG_CONFIG_HOME is unset. The
    /// installer does not write it. It holds three whole-number lines
    /// named messages, half_hours and gap_minutes. Blank lines and
    /// lines starting with # are allowed.
    ///
    /// Your messages last week is the title of the phone notice sent
    /// with --send.
    ///
    /// hub-week.timer runs hub week --send on Mondays at 09:00. After a
    /// missed Monday, it runs at the next start. A failed run retries
    /// after 10 minutes. The unit gives up after 3 runs within an hour.
    /// A run can fail after sending the notice, so the phone can
    /// receive it up to 3 times.
    ///
    /// Exit 0, No active day last week.: the OpenCode database is
    /// missing, which counts as no messages. With --send, the line is
    /// sent as the notice.
    ///
    /// Exit 1, an error naming the file and line: the OpenCode database
    /// cannot be read, or the baselines file cannot be read or has a
    /// wrong line. Nothing is sent.
    ///
    /// Exit 3, a hub: line with the reason: the phone notice was not
    /// sent.
    #[command(after_help = "Example: hub week --send")]
    Week(history::week::WeekArgs),
    /// Print sessions as JSON
    ///
    /// Prints one line of JSON with a session's messages, model steps,
    /// tool calls and subagents, from any program hub reads. Without
    /// --session it reads the session it runs in. session-review's
    /// scripts read it.
    ///
    /// It finds that session from OPENCODE_SESSION_ID or
    /// PI_SESSION_FILE. When neither is set, as in a command a Pi
    /// tool runs, it asks Herdr which session runs in the
    /// HERDR_PANE_ID pane.
    ///
    /// With --card it prints one line for each session of that card,
    /// oldest first. A key no card has exits 3.
    ///
    /// Output:
    ///
    /// The JSON has entries for each user message, reply and
    /// compaction, in the order the program saved them. A reply
    /// includes its provider, model, tokens and tool calls. Each tool
    /// call has its input, output and is_error. A failed call's output
    /// is its error message.
    ///
    /// The JSON has each OpenCode subagent with its replies' models and
    /// tokens. hub reads no Pi subagents.
    ///
    /// The JSON also has program (opencode or pi), session (the
    /// session's ID or file) and title.
    ///
    /// context_tokens is the context count from the program, as hub
    /// status shows it.
    ///
    /// With --card KEY, hub prints one JSON line per session of the
    /// card, oldest first. It prints nothing when the card has no
    /// sessions. A session the program no longer has is left out and
    /// named on standard error.
    ///
    /// Exit 2, hub knows no program whose session IDs look like ID;
    /// pass --program: the ID's shape cannot identify its program and
    /// --program was not given.
    ///
    /// Exit 3, a hub: line with the reason: no session is named and
    /// none is found, or --card names a key no card has.
    ///
    /// Exit 1, a hub: line with the reason: the named session is not on
    /// this machine, program data cannot be read, or the card cannot be
    /// read with --card.
    #[command(after_help = "Example: hub transcript")]
    Transcript(history::transcript::TranscriptArgs),
    /// Print a day's model steps
    ///
    /// Prints one line of JSON for each model step saved on DATE, a
    /// local day, in every OpenCode and Pi session on this machine,
    /// oldest first. session-review's day review reads it.
    ///
    /// A forked session's copies of its parent's steps are left out,
    /// so each step counts once. A Pi session file not changed since
    /// that day is skipped. hub keeps nothing. It reads each
    /// program's own data, so a day is there only as long as the
    /// program keeps it.
    ///
    /// Output:
    ///
    /// Each line is one model step. Its JSON fields are program,
    /// session, title, at_ms, provider, model and tokens. program is
    /// opencode or pi. at_ms is the step time in milliseconds since
    /// 1970.
    ///
    /// The tokens object has input, output, reasoning, cache_read and
    /// cache_write. input excludes cache reads, which cache_read
    /// counts. reasoning is 0 for Pi, which counts reasoning in output.
    ///
    /// provider and model are ? when the program did not save them.
    /// title is null when the program did not save it.
    ///
    /// Exit 2, 'DATE' is not a date such as 2026-12-16: DATE has
    /// another form.
    #[command(after_help = "Example: hub usage --date 2026-12-16")]
    Usage(history::usage::UsageArgs),
    /// Print a card's history
    ///
    /// Prints one card's state as the board gives it, then its Log
    /// lines and the hub's events about it from the last 7 days,
    /// oldest first. With --json each line is one JSON object. A key
    /// no card has exits 3.
    ///
    /// Output:
    ///
    /// The first line has state: STATE, next: VALUE. It gives the
    /// card's current state from one board read. It has the readiness
    /// value from hub board --json, then the next: line of the card
    /// details page. A done or dropped card has no next: line. If the
    /// board cannot be read, such as when Herdr is unavailable, the
    /// state line is omitted and standard error gives the reason.
    ///
    /// A Log line gives its day, a blank time and its text. Since Log
    /// lines have no time, a day's Log lines come before that day's
    /// events.
    ///
    /// An event line gives its local time, event word and other fields
    /// as name=value. Text lists are joined with commas. Fields are
    /// omitted when their value is an object, null, an empty list or a
    /// list with any non-text item. An event belongs to the card when
    /// its card field is KEY, or when it names a session of the card. A
    /// card session is one its Log links, or one whose name starts with
    /// the key, in any letter case.
    ///
    /// With --json, each line is one JSON object. The state line is
    /// {"state":CARD}, where CARD is the card object in hub board
    /// --json's cards list. A Log line is
    /// {"day":"2026-12-14","log":"TEXT"}. An event line is its
    /// events.jsonl object with every field.
    ///
    /// The last 7 days mean today and the 7 days before it, by local
    /// day. A card with no activity in them prints only its state line.
    ///
    /// Exit 3, no card KEY: no card has KEY.
    ///
    /// Exit 1, a hub: line with the reason: the card or a run folder
    /// cannot be read.
    #[command(after_help = "Example: hub timeline DEMO-KB-007")]
    Timeline(history::timeline::TimelineArgs),
    /// Start the next hub
    ///
    /// Starts the next hub in a new tab, in OpenCode or regent, on the
    /// model rules.md names for it, and gives it the handoff file. Then
    /// it checks the reasoning effort of its first reply. Run it when
    /// hub next or hub status says hand off now.
    ///
    /// Run it in the hub's own pane. The next hub starts with HUB_RUN
    /// set to the run folder. Its session title is NAME and then the
    /// heading of the handoff file. While the user is away, the file
    /// gains a section that gives the time and says to run hub back
    /// only on the user's word. hub handoff also moves the hubs to
    /// the top of the sidebar, as hub gather does.
    ///
    /// Output:
    ///
    /// The started line says the next hub's name, model and first-reply
    /// effort. For a regent hub it says started NAME in regent on
    /// MODEL; its first reply ran at EFFORT.
    ///
    /// review handoff PATH prints when this hub's session-review
    /// handoff is written. A review session's title comes from that
    /// handoff, as launch says for a worker with no card.
    ///
    /// no session review: hub cannot read this hub's session replaces
    /// that line when this hub runs in a program hub cannot read, such
    /// as Claude Code.
    ///
    /// A warning is added when hub rules would count more than 40 live
    /// rules: warning: N live rules, over 40; run hub rules prune and
    /// ask the user which to end.
    ///
    /// could not put the hubs on top: REASON; hub gather tries again is
    /// added when the hubs could not move to the top of the sidebar.
    ///
    /// While the user is away, the handoff file gains a The user is
    /// away section with the time and date.
    ///
    /// Exit 3 before starting anything: no live rule names a model for
    /// the harness, the handoff file does not exist, or hub handoff
    /// runs outside the hub's pane. If only an unapproved rule names
    /// the model, the line says to run hub rules import.
    ///
    /// Exit 3 before starting anything: the --regent-model line names
    /// no thinking level, such as #medium when the model is
    /// claude-bridge/claude-sonnet-5-5.
    ///
    /// Exit 3 before starting anything: pi does not list the model
    /// MODEL; run hub rules add with a --regent-model rule that names a
    /// model pi lists.
    ///
    /// Exit 3 before starting anything: regent's copy or the Claude
    /// bridge is missing. The message says regent: FILE is missing; run
    /// pde-installer install.
    ///
    /// Exit 1 before starting anything: regent --pi-args or pi
    /// --list-models failed for another reason. The tool's message is
    /// printed.
    ///
    /// Exit 3 after a later start step failed: started NAME, but
    /// REASON. Do not run hub handoff again because the next hub is
    /// already running.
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
    ///
    /// The handoff also takes the card's title, its linked plans and
    /// the project's row. The same card and row always give the same
    /// text. The worker is named after the key and the role, such as
    /// demo-kb-007-impl, and opens in the folder the row's repo names. A
    /// start never replaces a handoff file that holds other text.
    ///
    /// Output:
    ///
    /// wrote PATH prints when the handoff is written. PATH is a file
    /// named YYYYMMDD-<key>-<role>.md under
    /// ~/.local/state/pde/handoffs/. The launch instructions follow.
    ///
    /// With --dry-run, hub prints the handoff text. With --dry-run
    /// --json, it prints one line: {"handoff":"PATH","model":"MODEL"}.
    /// A dry run does not check whether the handoff file exists.
    ///
    /// The first seven checks run in this order:
    ///
    /// Exit 3, no card KEY: card list has no such card.
    ///
    /// Exit 3, KEY not todo (STAGE): only a todo card starts.
    ///
    /// Exit 3, KEY no criteria: add a checkbox under Acceptance
    /// Criteria: the card has no criteria.
    ///
    /// Exit 3, KEY waits on DEP: finish DEP or take it out of
    /// depends_on: DEP is a depends_on card that is not done, was
    /// dropped, or names no card.
    ///
    /// Exit 3, KEY paused; handoff PATH: start it from that handoff
    /// with hub launch: the newest paused; handoff PATH line in the
    /// card's Log, in any letter case, has no later move to active.
    ///
    /// Exit 3, KEY project not mapped: add [project.NAME] to FILE: the
    /// projects file has no row for the card's project.
    ///
    /// Exit 3, KEY handoff exists: move PATH away or start with hub
    /// launch: the handoff path has other text, such as a handoff
    /// written by hand. A start keeps a file that already has the same
    /// text.
    ///
    /// Exit 3 with a line naming the key: the key is too long for a
    /// worker's name.
    ///
    /// Exit 2, an error: line: --json was given without --dry-run.
    ///
    /// Exit 1, FILE: REASON: the projects file does not parse, or its
    /// repo is not an existing folder.
    ///
    /// Exit 1, SCRIPT: REASON: the routing script failed.
    ///
    /// After writing the handoff, failures match hub launch. launch
    /// refuses before the move with exit 3 if a live agent already has
    /// the worker's name. It refuses with exit 1 if card refuses the
    /// move to active, such as past the active limit. Nothing else has
    /// changed, so run start again when the cause is gone. If the card
    /// changed meanwhile, another start that day prints the handoff
    /// exists line.
    ///
    /// A failure after the move begins prints wrote PATH for MODEL,
    /// moved KEY to active, but REASON. The card is active, so start
    /// now prints not todo. Finish with hub launch from the folder
    /// named by the project's repo, because launch opens the worker in
    /// the current folder.
    ///
    /// A failure after the worker starts begins wrote PATH for MODEL,
    /// started NAME. It lists each later step that finished. The hub
    /// does the remaining steps by hand, as hub launch says.
    ///
    /// The projects file is ~/.config/pde/hub-projects.toml. It has one
    /// [project.NAME] table per project. NAME is the card's project
    /// field. Names with characters other than ASCII letters, digits,
    /// underscore or hyphen go in double quotes, such as [project."Dev
    /// Env"]. The project not mapped message prints the name that way.
    /// The user writes this file; no command changes it. A missing file
    /// maps no project.
    ///
    /// Each table may have these fields:
    ///
    /// repo is required. It must be the absolute path of an existing
    /// folder. A path such as ~/Projects/demo exits 1 with
    /// [project.Demo] repo must be an absolute path. A path that is not
    /// a folder exits 1 with [project.Demo] repo PATH is not a folder.
    /// A dry run checks both.
    ///
    /// default_branch is the branch a pull request targets.
    ///
    /// extra_instructions is text copied into each handoff for that
    /// project's cards.
    ///
    /// goals lists the project's design docs and roadmaps in the
    /// handoff. hub groom reads each one whole. When --project names a
    /// project with no goals, it refuses that project. A run with no
    /// --project leaves such a project out.
    ///
    /// An unknown field makes the whole file fail, for every project.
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
    ///
    /// The worker starts in the current folder. It opens in a new tab
    /// of the workspace whose label starts with the card's key, else
    /// in a new workspace such as demo-kb-007 impl. A name such as
    /// merge-553, whose key no card has, starts work with no card.
    /// That work opens in the hub's workspace, so run hub launch in
    /// the hub's own pane. After the start, hub watch watches the
    /// worker.
    ///
    /// The worker's session title is NAME and then the card's title,
    /// as in demo-kb-007-impl Retry failed uploads. Work with no card
    /// takes the first heading of the handoff file instead. So typing
    /// NAME into the session search of OpenCode or Pi finds the
    /// session.
    ///
    /// Output:
    ///
    /// The worker-start line is started NAME (PANE) on MODEL. With
    /// --harness agy it is started NAME (PANE) in agy on MODEL.
    /// Without --model, MODEL is the one the routing script picks for
    /// --kind, orchestrator by default.
    ///
    /// new workspace LABEL prints only when launch made a workspace.
    /// card list shows no KEY, so no card is linked prints only when
    /// NAME contains a key that no card has.
    ///
    /// the session has no title, since /rename failed: REASON prints
    /// only for an agy worker whose /rename failed. Launch continues.
    ///
    /// The card gets a Handoff PATH note with the worker's session, and
    /// notes.md gets a line. An agy worker's card gets no session
    /// because Herdr reports no session ID for agy.
    ///
    /// The session title starts with NAME, then the card's title. With
    /// no card, it uses the first # heading of HANDOFF without a
    /// leading Handoff:. Words after NAME end at the last whole word
    /// within 48 characters. If HANDOFF has no heading, the title is
    /// NAME alone. OpenCode gets the title as --title from PDE's
    /// opencode launcher. Pi gets it as --name. agy gets it through
    /// /rename before the handoff prompt.
    ///
    /// Exit 2, --model is required for an OpenCode worker: --harness
    /// opencode was given without --model.
    ///
    /// Exit 2, --kind needs --harness agy: --kind was given for an
    /// OpenCode worker.
    ///
    /// Exit 1, the routing script's message after its path: with
    /// --harness agy and no --model, the script found no model, such
    /// as when agy models lists none of the kind's models. Nothing
    /// changed. Launch again once a model is back, or pass --model.
    ///
    /// Exit 3 before changing anything: HANDOFF does not exist, a live
    /// agent already has NAME, or work with no card runs outside the
    /// hub's pane. For --harness agy, the current folder path must also
    /// be UTF-8.
    ///
    /// Exit 1 with card's message: card refused the move to active,
    /// such as past the active limit. Nothing changed.
    ///
    /// A failure after the move prints moved KEY to active, but REASON.
    ///
    /// A failure after the worker starts prints started NAME, sent the
    /// handoff prompt, added the card note, but REASON. The line lists
    /// each later step that finished. The hub does the rest by hand.
    /// Running launch again fails because NAME is already running.
    ///
    /// With --successor, exit 3 before changing anything when launch
    /// runs outside OpenCode, no live agent runs the caller's session,
    /// or that session has no reply to get its model from.
    ///
    /// With --successor in a Pi session, exit 3: hub cannot launch a
    /// successor from a Pi session yet.
    ///
    /// Exit 2, an error: line: --successor was combined with --harness,
    /// --model or --workspace.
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
    /// start, hub watch watches it from now on. A report NAME wrote
    /// before the adopt still counts, so hub watch does not prod it.
    ///
    /// Run it in the hub's own pane. For an auto hub, the handoff also
    /// names its run, the one run folder whose event log names NAME as
    /// its hub. When none or more than one does, it names no run, and
    /// hub clean closes only NAME's tab. hub adopt also moves the hubs
    /// to the top of the sidebar, as hub gather does.
    ///
    /// Output:
    ///
    /// When OLD is a hub and its review handoff is written, the output
    /// says adopted OLD; hub clean closes its tab once it is idle, then
    /// hub next --start-reviews starts review-OLD.
    ///
    /// When OLD is a hub but its session cannot be read, the output
    /// says adopted OLD; hub clean closes its tab once it is idle,
    /// followed by no session review: hub cannot read this hub's
    /// session.
    ///
    /// When NAME is not a hub, the output says adopted worker NAME; hub
    /// watch watches it now.
    ///
    /// could not put the hubs on top: REASON; hub gather tries again is
    /// added when the hubs could not move to the top of the sidebar.
    ///
    /// Exit 3, OLD is not an auto hub or an older hub left without hub
    /// handoff: OLD is a hub adopt cannot take over.
    ///
    /// Exit 3, OLD has sent no end brief to this run folder yet: OLD is
    /// an auto hub and the run folder has no report-OLD file, whether
    /// read or unread.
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
    /// --orphans cleans the sessions of each run whose hub ended.
    /// Every form keeps a session with a saved wait, even when its pane
    /// shows no mark.
    ///
    /// In a workspace that closes with an auto hub, each agent is
    /// judged by its own state, and a tab of shells that run nothing
    /// closes. When hub cannot tell its own pane, or cannot read Herdr
    /// or the run folder, no workspace closes this way, and only the
    /// adopted auto hub's own tab closes.
    ///
    /// Output:
    ///
    /// closed NAME: WHY prints when a to-close session's tab closes. It
    /// also names a finished to-close session of another run that
    /// shares the tab.
    ///
    /// parked NAME: KEY in-review prints when a to-park session is
    /// parked. Sessions from another run get no parked line.
    ///
    /// closed pane PANE-ID: run over prints when a tab of shells
    /// running nothing closes. It names each pane, such as P1, P2.
    ///
    /// closed workspace LABEL: run over prints when a workspace closes.
    ///
    /// forgot NAME prints when a parked session is live again.
    ///
    /// kept NAME: WHY prints for each kept session. It also prints for
    /// a finished session whose tab holds other work, with reason its
    /// tab holds other work. In a closing workspace, a session that is
    /// not finished gets a line such as kept NAME: working. A session
    /// from another run gets a line only when its planned tab close is
    /// stopped.
    ///
    /// kept pane PANE-ID: WHY prints when a pane keeps a tab of a
    /// closing workspace open. WHY is shell in use, agent with no name
    /// or focused.
    ///
    /// kept workspaces of OLD: WHY prints when clean cannot tell which
    /// workspaces of OLD's run may close, such as when this hub's pane
    /// is unknown.
    ///
    /// nothing to close prints when nothing changed. kept every
    /// session: REASON prints when card or a request file cannot be
    /// read.
    ///
    /// With --dry-run, would close, would park and would forget
    /// describe what would happen. Nothing changes.
    ///
    /// With --open-runs, hub prints each run folder, then that run's
    /// lines. no open hub prints when no run has an open hub.
    ///
    /// skipped DIR: why prints when the run folder's log cannot be
    /// read. The folder is left alone because its hub is unknown.
    ///
    /// skipped DIR: hub NAME belongs to a newer run prints when another
    /// run folder named the same hub later.
    ///
    /// skipped DIR: auto run under way prints when DIR is an auto run
    /// folder with approved.md and its auto hub has not written its end
    /// brief, report-auto-hub-N.md.
    ///
    /// With --orphans, hub prints each run folder whose hub ended, then
    /// that run's lines. no ended run prints when no run whose hub
    /// ended holds a session to clean.
    ///
    /// With --orphans, skipped DIR: why prints when the sessions of DIR,
    /// a run whose hub ended, cannot be read. The sessions only it names
    /// stay, and the other runs are still cleaned. skipped DIR: auto run
    /// under way prints as with --open-runs.
    ///
    /// With --open-runs or --orphans, if any run fails, hub exits with
    /// that run's exit code after printing the other runs' lines.
    ///
    /// With --orphans, hub exits 1 when session-waits.json cannot be
    /// read, and no tab closes. It exits 3 when a run's log or the
    /// sessions of a run with an open hub cannot be read, since that
    /// run may name any session. No tab closes, and the error names
    /// each such run as skipped DIR: why.
    #[command(after_help = "Example: hub clean --dry-run")]
    Clean(sessions::clean::CleanArgs),
    /// Close one tab, keep its ID
    ///
    /// Parks one to-park session now, rather than waiting for hub
    /// clean. It saves the session's ID, adds it to its card and closes
    /// its tab. A later hub send reopens it. A session in another state
    /// stays, and the reason prints.
    ///
    /// The saved ID is the session NAME was launched as, from the
    /// card's Log, even when a nested opencode run made Herdr show
    /// another. hub clean parks the same way.
    ///
    /// Output:
    ///
    /// parked NAME on KEY prints when the session is parked.
    ///
    /// Exit 3, no session NAME: the run has no session with that name.
    ///
    /// Exit 3, NAME stays: REASON: the session is not to-park.
    #[command(after_help = "Example: hub park docs-fix")]
    Park(sessions::park::ParkArgs),
    /// Close one worker's tab now
    ///
    /// Saves the worker's session on its card, then closes its tab. A
    /// worker in its turn stays unless --force is given. A hub stays,
    /// and so does a tab that holds other work.
    ///
    /// Output:
    ///
    /// stopped NAME, session saved on KEY prints when the worker's
    /// session is saved on its card and its tab closes.
    ///
    /// stopped NAME, no card prints when the worker has no card and its
    /// tab closes.
    ///
    /// Exit 3, no live session NAME: the run has no running session
    /// with that name.
    ///
    /// Exit 3, NAME stays: it is a hub: NAME is a hub.
    ///
    /// Exit 3, NAME stays: working, add --force to stop it: the worker
    /// is in its turn and --force was not given.
    ///
    /// Exit 3, NAME stays: its card cannot be read: card cannot read
    /// the worker's card.
    ///
    /// Exit 3, NAME stays: its tab holds other work: another pane of
    /// the tab runs something.
    #[command(after_help = "Example: hub stop docs-fix")]
    Stop(sessions::stop::StopArgs),
    /// The steps of an auto run
    ///
    /// An auto run works a list of cards the user approved, without the
    /// user, until each stops at a pull request or a question. Run its
    /// steps in the order todo, check, approve, now. Each step needs
    /// --run DIR, the auto run's folder. In a hub's pane, $HUB_RUN is
    /// that hub's own folder.
    ///
    /// Output:
    ///
    /// hub auto todo prints the todo cards and writes them to todo.md.
    /// With no todo cards, it prints No todo cards.
    ///
    /// hub auto check prints run N: K cards to run when run.md passes.
    ///
    /// hub auto approve prints approved run N: K cards when the user
    /// said yes and approved.md is saved, or when the run folder
    /// already holds approved.md for the same run.md.
    ///
    /// hub auto now writes and prints brief-now.md. It prints Auto run
    /// N, one line per card, and Questions for you: N. A card with an
    /// open question gets (needs you). Each open question on a card
    /// under ## Run gets a line - KEY Q3, asked DATE TITLE.
    ///
    /// Exit 3, one line per problem: check found problems in run.md,
    /// such as no Run tier: line that names T1, T2 or T3.
    ///
    /// Exit 3, the run is not approved; start nothing: now ran before
    /// the run was approved.
    ///
    /// hub auto approve asks the user to approve run.md. It checks the
    /// list as hub auto check does and files it with request, the
    /// program of pdev, the approval gate. The user answers in the
    /// Herdr popup, on the phone, or in a terminal with pde-pr-approve
    /// ID. The card shows the run's tier and cards, as hub approval
    /// --help says. After a yes, hub approval run writes approved.md,
    /// and the command prints approved run N: K cards. For a new
    /// request it first reads the board with card list, which can take
    /// half a minute. It then waits up to 90 seconds for the answer,
    /// and prints one line that starts with hub: for each exit but 0.
    ///
    /// approve exit 1: the approval program is missing, failed or was
    /// stopped. Do what the line says.
    ///
    /// approve exit 2: run.md fails its check, the request was refused,
    /// or approved.md holds another list than run.md. The user was
    /// asked nothing. Fix what the line names.
    ///
    /// approve exit 3: the user has not answered yet. Run the command
    /// again later, or when the user says they answered. Never answer
    /// the request yourself. When request printed the request's ID, the
    /// line gives the pde-pr-approve ID command for a user whom no
    /// popup or phone question reached. Nothing wakes the hub when the
    /// user answers later.
    ///
    /// approve exit 4: the user said no. Ask the user what to change in
    /// run.md.
    ///
    /// approve exit 5: the user said yes, but approved.md was not
    /// written, such as when run.md changed after the user was asked.
    /// Do what the line says.
    ///
    /// approve exit 6: the write of approved.md was cut off. Run the
    /// command again.
    ///
    /// While an answer is not read, the command keeps its request as
    /// approval-request.json in the run folder, and hands it to request
    /// on standard input. A rerun for the same run.md hands over the
    /// same bytes and reads that answer. An edited run.md, and a rerun
    /// after exit 2, 4, 5 or 6, asks the user again, so it takes no
    /// --retry as the rules commands do. When the run folder holds
    /// approved.md, the command asks nothing. It prints the approval
    /// when approved.md ends with the text of run.md, and exits 2 when
    /// run.md was edited after the yes.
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
    ///
    /// The wait's ID is flag:NAME. A second flag keeps the old reason
    /// in the log session-waits-log.jsonl. For a worker on this
    /// machine, it then sets the mark of every worker there. A
    /// blocked session and one with a saved wait are marked, and any
    /// other mark is cleared. A hub's own row is marked and cleared
    /// only by hub flag and hub unflag. Without --machine it also
    /// sets the agent list as hub restore does.
    ///
    /// Output:
    ///
    /// flagged NAME is printed when the one-line wait is saved. The
    /// wait is in session-waits.json under ~/.local/state/pde/hub.
    ///
    /// Marks not synced: starts a final line when setting every
    /// worker's mark on this PC failed. The wait remains saved and the
    /// command exits 0. hub watch sets the marks again each minute.
    ///
    /// could not set the go to list: REASON means setting the agent
    /// list failed.
    ///
    /// With --machine, no wait saved, since the session is on another
    /// machine means the mark was set but no wait was saved.
    ///
    /// Exit 3, flag needs --why: --why is missing or blank; nothing
    /// changes.
    ///
    /// Exit 3, --why must be one line: --why has a line break; nothing
    /// changes.
    ///
    /// Exit 3, hub flag --machine needs a session name: --machine had
    /// no NAME.
    ///
    /// Exit 1, a hub: line with the reason: session-waits.json could
    /// not be read or written. An unreadable file is never replaced.
    ///
    /// The failed step's exit code, with a reason starting hub: saved
    /// the wait flag:NAME, but: the wait was saved, then setting a hub
    /// row's mark failed. With --machine no wait is saved, so a failed
    /// mark uses Herdr's error.
    #[command(after_help = "Example: hub flag docs-fix \\\n  --why \"review the plan\"")]
    Flag(layout::flag::FlagArgs),
    /// Clear the "needs you" mark
    ///
    /// Ends the wait that hub flag saved, logs the reason, and
    /// removes the mark. Run it when you send the session the
    /// user's answer. It refuses without --why, and ends no
    /// question. It works for a session that is gone. With
    /// --machine it only removes the mark.
    ///
    /// A mark with no saved wait is cleared as well. For a worker on
    /// this machine, it then sets every worker's mark as hub flag
    /// does. So the mark stays on a session that is blocked or still
    /// asks a question. Without --machine it also sets the agent
    /// list as hub restore does, unless the session is gone.
    ///
    /// Output:
    ///
    /// unflagged NAME is printed when the flag wait ends, its reason is
    /// logged and the mark is cleared.
    ///
    /// NAME is gone, so no mark was cleared is added for a missing
    /// session, after its wait ends.
    ///
    /// Marks not synced: starts a final line when setting every
    /// worker's mark on this PC failed. The wait remains ended and the
    /// command exits 0. hub watch sets the marks again each minute.
    ///
    /// could not set the go to list: REASON means setting the agent
    /// list failed.
    ///
    /// Exit 3, unflag needs --why: --why is missing or blank; nothing
    /// changes.
    ///
    /// Exit 3, --why must be one line: --why has a line break; nothing
    /// changes.
    ///
    /// Exit 1, a hub: line with the reason: session-waits.json could
    /// not be read or written. An unreadable file is never replaced.
    ///
    /// The failed step's exit code, with a reason starting hub: ended
    /// the wait flag:NAME, but: the wait ended, then clearing the mark
    /// failed. With --machine no wait ends, so a failed clear uses
    /// Herdr's error.
    #[command(after_help = "Example: hub unflag docs-fix \\\n  --why \"answered\"")]
    Unflag(layout::unflag::UnflagArgs),
    /// Is an OpenCode session alive
    ///
    /// Reads this machine's OpenCode database and prints the message
    /// count, the newest time, the last tool, and working, finished or
    /// stopped. It sees subagents that Herdr does not list. Run it
    /// before you call a session dead.
    ///
    /// Output:
    ///
    /// For example, 42 messages, newest 14:05:09, last tool bash,
    /// working shows the session's activity. The final word is working,
    /// finished or stopped.
    ///
    /// Exit 1, no OpenCode session SESSION on this machine: the
    /// database has no such session.
    ///
    /// Exit 3, hub cannot read the activity of a Pi session yet:
    /// SESSION is the absolute path to its .jsonl file.
    ///
    /// Exit 2, hub knows no program whose session IDs look like
    /// SESSION: SESSION has neither supported shape.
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
    ///
    /// Output:
    ///
    /// The columns are REF, SESSION, STATE, AGE and SUMMARY. Rows are
    /// newest change first. They include requests changed in the last
    /// day from each live session, and every open request.
    ///
    /// SESSION is - when no live session filed the request. AGE counts
    /// from the last change.
    ///
    /// SUMMARY comes from the card object saved in each request file.
    /// It has the tool's label when present, the action and target,
    /// then the place. A card with a label and no action shows Tracker,
    /// PROJ project. A file with no card or an empty card shows -. With
    /// --json, summary is under the summary key.
    ///
    /// time_left appears only with --json. It gives the time left
    /// before a pending request expires, such as 3h55m. It is null for
    /// other states and when hub cannot read the request's last-change
    /// time.
    ///
    /// No requests from live sessions in the last day. prints when
    /// there are no rows.
    ///
    /// requests: N files did not parse is the last line when files
    /// could not be read. It names the unreadable files.
    ///
    /// The file's state is printed unless a special state applies. A
    /// pending or approved request becomes expired 4 hours after its
    /// last change, when it can no longer run. A request still running
    /// 4 hours after its last change is a run that died. It shows only
    /// as a live session's request.
    ///
    /// A request shows needs a newer hub at any age when its version is
    /// a whole number greater than this hub's version. A newer pdev
    /// wrote it and may still answer or run it. hub cannot tell if it
    /// is waiting, so it does not count the file as open. hub clean
    /// keeps its filing session for 4 hours after the last change, with
    /// reason request needs a newer hub. Update hub to read the state.
    ///
    /// A request shows unknown version when it has no version or
    /// another kind of version. No pdev answers or runs it, and hub
    /// does not count it as open. hub clean keeps its filing session
    /// for 1 hour after the last change, as it does for a request that
    /// ran.
    #[command(after_help = "Example: hub requests --json")]
    Requests(decisions::requests::RequestsArgs),
    /// Show a tab or the next hub
    ///
    /// With a name, shows that session's tab. With none, shows the hub
    /// after the one you look at, in sidebar order, wrapping to the
    /// first. A hub is an agent whose name ends in -hub-N. In Herdr,
    /// the prefix key then shift+h runs `hub go`.
    ///
    /// With a name, hub go does what the g key does in regent's /q
    /// list.
    ///
    /// Output:
    ///
    /// showing NAME means the next hub in the sidebar is shown, or
    /// NAME's tab is shown when a name was given.
    ///
    /// Exit 3, no such session: NAME: Herdr has no session NAME.
    ///
    /// Exit 3, no hub is running: no hub is running.
    #[command(after_help = "Example: hub go docs-fix")]
    Go(layout::go::GoArgs),
    /// Put hubs at the sidebar top
    ///
    /// Moves every hub's workspace on this machine to the top of the
    /// sidebar. Hubs named kanban-hub-N come first, then the desk, then
    /// the other hubs. It also cuts the agent list to the front hubs,
    /// the agents on the desk and the sessions that wait on the user.
    /// A hub runs it when it starts.
    ///
    /// Output:
    ///
    /// at the top: IDS means the hubs' workspaces and the desk are at
    /// the sidebar top. IDS are workspace IDs.
    ///
    /// Exit 3, no hub is running: no hub is running.
    #[command(after_help = "Example: hub gather")]
    Gather(layout::gather::GatherArgs),
    /// Make the user's desk
    ///
    /// Makes the desk workspace when it is missing, with hub board in
    /// its first tab and a shell in its second. Then it moves the desk
    /// below the hubs named kanban-hub-N, as hub gather does. Run it to
    /// set up the workspace you watch from a phone. Its steps put an
    /// agent on the desk, take it off, or set its place.
    ///
    /// Output:
    ///
    /// The success line made desk: board, then shell means hub desk
    /// created the desk. The line desk is open means the desk already
    /// exists.
    ///
    /// hub desk add NAME prints NAME is on the desk when NAME's pane is
    /// the desk's last tab.
    ///
    /// hub desk rm NAME prints NAME is off the desk when NAME's pane
    /// moves to a new workspace named NAME.
    ///
    /// hub desk move NAME N prints NAME is at place N on the desk when
    /// NAME is the Nth agent there.
    ///
    /// Exit 3, no desk is open; hub desk makes one: add, rm or move ran
    /// without an open desk.
    ///
    /// Exit 3, NAME is not on the desk: rm or move named an agent not
    /// on the desk.
    ///
    /// Exit 2, the place must be 1 to COUNT: move got a place outside
    /// that range.
    #[command(after_help = "Example: hub desk")]
    Desk(layout::desk::DeskArgs),
    /// Put back hubs and desk
    ///
    /// Sets the agent list again on this machine. It shows the front
    /// hubs, then the agents on the desk in tab order, then the sessions
    /// that wait on the user. It moves no workspace. The pde.hub Herdr
    /// plugin runs it when Herdr starts, when it detects an agent and
    /// when a pane or tab moves, and hub watch runs it every 5
    /// seconds.
    ///
    /// The list is headed go to, and the desk's board comes before
    /// the desk's agents. Each run folder without approved.md gives
    /// one front hub. That is the live agent that last ran hub next
    /// or hub watch start in the folder. The agent counts only when
    /// it has no name, or a hub's name that is not an auto hub's.
    /// The front hubs show in the order their run folders were made,
    /// oldest first. When no folder gives one, the front hub is the
    /// live kanban-hub-N with the highest N. The plugin passes
    /// --start-board only when Herdr starts.
    ///
    /// Output:
    ///
    /// changed: NAMES lists each pane whose tag changed, and desk.
    ///
    /// nothing changed means no tag changed.
    ///
    /// With --start-board, started the board in the desk follows either
    /// of those two lines when the board starts.
    ///
    /// With --start-board, could not start the board: REASON means the
    /// board did not start.
    #[command(after_help = "Example: hub restore")]
    Restore(layout::restore::RestoreArgs),
    /// Cards, sessions and gauges
    ///
    /// --print, --dump and --control each draw
    /// a new board, not the one that listens.
    /// --json prints one read for the Pi hub.
    ///
    /// Its WAITING ON YOU rows come from every
    /// hub on this machine that Herdr lists,
    /// auto hubs included. That is each
    /// ~/.local/state/herdr-hub.* folder that
    /// hub watch start named a hub for. The
    /// board ignores HUB_RUN.
    ///
    /// The first screen is sized for a 40 by 16 phone screen. Its top
    /// line shows how long the user was away and the board status, such
    /// as away 1h29m · read 10:42 0.6s. A new board shows saved HH:MM ·
    /// reading until its first read finishes.
    ///
    /// Faults appear as red ! rows at the top. They include hub watcher
    /// stopped when a hub runs and hub watch is stopped or has saved no
    /// faults file for 3 minutes, each fault that hub watch saved, auto
    /// run N stalled since TIME for a run approved in the last 24
    /// hours, as reported by hub watch, and any source the read could
    /// not get. Saved faults include kanban-hub-1 is not listening, 2
    /// reports unread, 40 tabs belong to no live hub and DEMO-12
    /// PR #336 fails, no hub to fix it.
    ///
    /// Five blocks follow: WAITING ON YOU, SINCE YOU LEFT, ACTIVE, IN
    /// REVIEW and QUEUE. Each heading ends in its page key, such as
    /// [3]. A block with more rows has a dim fold row that summarizes
    /// the rest. The WAITING ON YOU fold row names an auto hub by its
    /// run and calls a question old when it was not asked today.
    ///
    /// From 100 columns, each WAITING ON YOU row can have a
    /// dim line with its question or why its tab waits. Each ACTIVE row
    /// can have a dim line with its card's newest event since the
    /// visit. Rows with neither have no extra line.
    ///
    /// Below 100 columns, the bottom line shows 4 sessions and machine
    /// and ? help. At 100 columns or more, it shows each page key, help
    /// and quit. WAITING ON YOU and SINCE YOU LEFT sit left of ACTIVE,
    /// IN REVIEW and QUEUE. Below 100 columns, the blocks stack. On a
    /// 40 by 16 screen, full earlier blocks can push the QUEUE heading
    /// off screen. Moving the choice down scrolls to it.
    ///
    /// Below 100 columns, WAITING ON YOU shows 3 rows. At 100 columns
    /// or more, it shows 6. Its heading counts the rows. A row
    /// represents one card that waits on the user, with that card's
    /// open questions and waiting sessions. Its tag is answer for a
    /// card with an open question, or see tab when only a worker waits
    /// in its tab. It shows the questions from hub waiting. Questions
    /// asked today come first, then see tab rows, then older questions,
    /// newest first. A waiting session without a card key has its own
    /// row. An auto hub's row says Hub of auto run N; other rows use
    /// the session name. With no hub running, it says no hub running.
    ///
    /// Below 100 columns, SINCE YOU LEFT shows 1 row. At 100 columns or
    /// more, it shows 7. Its heading gives the saved time and number of
    /// cards, or SINCE YOU LEFT newest if no time is saved. Rows show
    /// cards changed after the saved time, newest first, with the time
    /// and newest event. The row ends in report for a worker report,
    /// new worker for a launch, or finished for a parked worker. Other
    /// events show their own text. Events for an auto hub share a Hub
    /// of auto run N row. Other events without a card share one hub
    /// row. After saving a time, the block also reads runs whose hub
    /// ended, so events from before the hub ended still appear.
    ///
    /// ACTIVE shows 2 rows at either width. Its heading counts active
    /// cards against the active limit from card board, then counts
    /// cards at work. The count turns yellow above the limit. It omits
    /// max when card board gave no limits. Rows list active cards with
    /// a worker at work first, then cards with no worker, then idle
    /// cards.
    ///
    /// IN REVIEW shows only its heading below 100 columns. At 100
    /// columns or more, it shows 6 rows. Its heading counts cards in
    /// review against the limit, then counts pull requests with failed
    /// checks.
    ///
    /// QUEUE shows only its heading. Its heading counts todo cards and
    /// those ready to start. Page 6's project filter does not change
    /// these counts.
    ///
    /// Rows start with a status word, then a card key. you means the
    /// card waits on the user. run means a worker is at work. A worker
    /// counts as at work while Herdr shows it working, or for 30
    /// minutes after its status-NAME.md in a live hub's run folder last
    /// changed. idle means a card has a worker but none is at work. A
    /// worker waiting on the user does not count as at work, so ACTIVE
    /// and page 3 list that card as idle. none means the card has no
    /// worker. rev means the card is to review. Page 5 pull request
    /// rows have no status word and end in their check word.
    /// First-screen WAITING ON YOU and ACTIVE rows also omit the status
    /// word. ACTIVE rows also omit the project label.
    ///
    /// A card key is the ID at the start of the card's name, such as
    /// DEMO-KB-001. Events and waiting sessions have no card field. The
    /// board takes their card key from the first word that contains a
    /// card key, such as DEMO-KB-001 in the session name
    /// demo-kb-001-build.
    ///
    /// NO_COLOR turns colors off. Cyan means at work and marks new
    /// worker. Magenta means waiting on the user and marks answer and
    /// see tab. Green means ready for review, passing, finished or ok;
    /// it marks pass and finished. Yellow means held up; it marks
    /// blocked, none or a question's age. Red means a problem and marks
    /// fails. Dim marks idle, fold marks, event times, and Idle and
    /// Draft counts. Default color marks bold group names and page 4
    /// session rows. Group counts use their own color.
    ///
    /// Keys 1 to 6 open pages under a breadcrumb such as < 3 ACTIVE.
    /// Pages 1, 3, 5 and 6 list cards by group. An open group shows 4
    /// rows, or 6 for WAITING ON YOU and IN REVIEW, then + N more. Page
    /// 1 has no group heading.
    ///
    /// Page 1 lists WAITING ON YOU rows, each with a detail line. A
    /// question line gives the oldest question's age, the number of
    /// others and the newest question. A tab line says why its worker
    /// waits. When a card is in review, the page ends with then: review
    /// N cards, which opens page 5.
    ///
    /// Page 2 lists SINCE YOU LEFT cards. A row tap shows each event
    /// with its time and word, and adds the event count to the row.
    /// Another tap hides the events.
    ///
    /// Page 3 has WORKING, NO WORKER, IDLE and BLOCKED groups. Its
    /// breadcrumb shows ACTIVE counts. BLOCKED starts folded and
    /// appears only when it has a card. IDLE is folded below 100
    /// columns and open at 100 columns or more. A tap folds or opens
    /// IDLE until the width crosses 100 again. Todo and draft cards
    /// appear on page 6, not page 3.
    ///
    /// Page 4 lists faults as red ! rows, or a green hub watcher ok row
    /// when there are no faults. It then shows file-watch slots in use
    /// as WATCH, with high at 90 percent, free disk as DISK, and
    /// sessions grouped as hub clean decides: NEEDS YOU, AT WORK OR
    /// WAITING ON THE HUB, then one fold row for KEPT, SAFE TO CLOSE
    /// and PARKED, such as > KEPT 11 · SAFE TO CLOSE 3 · PARKED 18.
    /// When it fits,
    /// the AT WORK OR WAITING ON THE HUB heading counts sessions at
    /// work. At 40 columns there is no room for that count. Tapping the
    /// fold row shows or hides all three groups. Each session row shows
    /// its name, a context bar full at 150K tokens, context in
    /// thousands and why it is in its group. A long reason goes on the
    /// line below.
    ///
    /// Page 5 lists IN REVIEW cards, each with its pull request line
    /// below, then OTHER PULL REQUESTS, failing ones first. A card
    /// whose branch is behind the default branch, or conflicts with it,
    /// adds behind or conflict (2 files) to its pull request line, such
    /// as Demo #301 pass, behind. Under OTHER PULL REQUESTS the words
    /// show on a line below the card's pull request. Only an active or
    /// in-review card with a running worker on this PC is checked. A
    /// pull request label is the project of a read card whose prs link names
    /// the same repository, or the repository name after /, such as
    /// app. Passing pull requests without a card share a row. The IN
    /// REVIEW heading shows its limit. The OTHER PULL REQUESTS heading
    /// shows its failing count.
    ///
    /// Page 5 reads pull requests only from the prs tool cache at
    /// ~/.cache/prs/list.json. A pull request belongs to a card only
    /// when the card's prs link names the same repository and number.
    /// The board reads notes for every active and in-review card. An
    /// in-review card whose link names an open pull request shows its
    /// pull request line. A card whose note cannot be read shows no
    /// such line, and its pull request appears under OTHER PULL
    /// REQUESTS.
    ///
    /// Page 6 has todo and draft cards in READY, WAITING ON DEP,
    /// REFINEMENTS and DRAFT groups. READY has todo cards that can
    /// start. WAITING ON DEP has todo cards held back by a depends_on
    /// card, with a line naming the card they wait on. REFINEMENTS has
    /// draft cards with a waiting proposal, to review in /qg, and shows
    /// only while it holds one. DRAFT has todo cards without acceptance
    /// criteria, then draft cards, and starts folded. A row starts with
    /// you when its card's next step belongs to the user.
    /// The top line names the filter and sort. Long project names are
    /// cut with ~. Cards without a project appear only under all.
    ///
    /// Opening a row shows card details, including open questions and
    /// each worker's status line with its age. It prints the next step
    /// from --json, with its detail when one exists. A waiting
    /// session's page adds its status line. A question's page shows its
    /// key, number, asked date and age in days. A card page ends with a
    /// TIMELINE block from hub timeline KEY. It says nothing in the
    /// last 7 days when empty, or could not read the timeline: REASON
    /// on failure. If card show fails, it says could not read the card:
    /// REASON. The board reads the card note and timeline each time the
    /// page opens, not on its 10-second read. It shows reading the
    /// timeline while loading, or reading the card when the card has no
    /// note yet.
    ///
    /// Keys 1 to 6 open their pages. Tab cycles through pages 1 to 5
    /// and back to the first screen, skipping page 6. Esc, q or a
    /// breadcrumb tap returns from a page and restores the prior chosen
    /// row. q quits from the first screen, and Ctrl-C quits anywhere. ?
    /// opens help for the first screen or current page. r reads again;
    /// the board also reads every 10 seconds.
    ///
    /// On the first screen and pages 1, 3, 5 and 6, j, k, up, down,
    /// page keys and the wheel move the choice. The choice is drawn
    /// reversed across the row. It starts on the first row. A column
    /// scrolls to keep it visible when rows do not fit, including below
    /// faults. Blank lines and dim rows such as nothing new cannot be
    /// chosen. A new read or visit time keeps the chosen row when that
    /// row remains.
    ///
    /// At 100 columns or more, h, l and left and right arrows move the
    /// choice to the nearest row in the other column. The choice moves
    /// down the left column, then the right.
    ///
    /// Enter, space or a tap acts on the chosen first-screen row. A
    /// WAITING ON YOU, ACTIVE or IN REVIEW row, or its dim line, opens
    /// details. A block heading opens its page, a fault opens page 4,
    /// and a SINCE YOU LEFT row opens page 2. A fold row opens its
    /// block page with the rows it sums up shown. These rows remain
    /// shown when the page is opened again, including after + N more on
    /// a page.
    ///
    /// On pages 1, 3, 5 and 6, tapping a heading folds or opens it.
    /// Tapping a row opens its details. Enter or space acts on the
    /// chosen row. On page 2 and a details page, j, k, page keys and
    /// the wheel scroll. Any tap, Enter, space, q or Esc returns from a
    /// details page. On page 4, j, k, arrows and page keys move the
    /// choice.
    ///
    /// On page 4, tapping a row only chooses it. The bottom bar then
    /// says -> jump to NAME. Tapping the bar shows that session in
    /// Herdr. A failed jump shows jump failed: REASON on the bottom
    /// line. Enter also jumps, but only after 0.7 seconds with no
    /// input, so an Enter after a tap does not jump at once.
    ///
    /// On page 6, f cycles through one project at a time, each
    /// project's todo or draft cards in turn, then all projects. o
    /// switches sorting between in-progress first, card list order, and
    /// needs-you first, which puts you rows first in each group. f and
    /// o do nothing on other pages or the first screen. A new board
    /// starts with all and in-progress first.
    ///
    /// c lists SAFE TO CLOSE sessions, marked close or park, and ends
    /// with + N more when the list does not fit. The list stays fixed
    /// while open. If nothing can close or no hub runs, c says so and
    /// changes nothing. After the list has been open for 1 second with
    /// no key for 0.7 seconds, y closes and parks the listed sessions
    /// from any hub and shows the output. It includes a kept line for
    /// anything it now keeps. Any other key or a tap cancels.
    ///
    /// On a todo card's details page, s reads the model a worker would
    /// use. The page shows reading the model meanwhile, then asks Start
    /// KEY in PROJECT on MODEL? If no hub or several non-auto hubs run,
    /// s says so and starts nothing. If the card cannot start, the page
    /// shows why. With --control, s says it starts nothing. Enter
    /// starts the worker in the folder of the one running non-auto hub,
    /// as hub start --run DIR KEY --model MODEL does, and shows its
    /// output. Enter counts after the question has appeared for 1
    /// second with no key for 0.7 seconds. Any other key or a tap
    /// cancels.
    ///
    /// The bottom line on pages 1 to 6 shows esc back, ? help and
    /// status. A details or help page says tap or q to go back. A todo
    /// card's details page says s start and tap or q to go back.
    ///
    /// The board stores the latest key or tap time in board-seen under
    /// ~/.local/state/pde/hub. SINCE YOU LEFT uses that time. A visit
    /// is one stretch of board use, ending after 10 quiet minutes
    /// without a key or tap. Taps while reading do not start a new
    /// visit. The live board writes board-seen at most once a minute
    /// and once more on exit. --print, --dump, --control and --json
    /// read it but do not write it, so an agent's board read does not
    /// hide news from the user. A window resize does not change the
    /// saved time.
    ///
    /// The live board saves each read in board-snapshot.json under
    /// ~/.local/state/pde/hub. --print, --dump and --control do not
    /// save or load that snapshot.
    ///
    /// Output:
    ///
    /// --print shows one screen as text.
    ///
    /// --dump shows screen elements as one JSON line.
    ///
    /// --send STEP shows the screen after the step as one JSON line.
    ///
    /// With --json, one read prints as one JSON line. A failed card
    /// read of questions or cards still exits 0. The problems field
    /// then has a questions: or cards: line.
    ///
    /// JSON fields:
    ///
    /// read_at is the read time, such as 15:06.
    ///
    /// waits lists the waits from hub waiting. Each has id, kind,
    /// number, text, card, session, asked_at and answer_with.
    /// answer_with is a command or key, or the card step's detail.
    ///
    /// questions lists waiting questions, newest first and undated
    /// last. Each has key, card_title, card_number, title and asked_on,
    /// plus text, choices, recommended, recommended_why and
    /// if_no_reply.
    ///
    /// waiting_count has the list length and the first number on the
    /// strip.
    ///
    /// waiting_sessions lists the name and why for each session waiting
    /// in its tab.
    ///
    /// session_questions lists questions saved with hub ask --session,
    /// oldest first. Each has id, session, title and the same split
    /// parts as questions.
    ///
    /// active and in_review hold the counts and limits shown in their
    /// headings. active also has working. in_review also has failing.
    /// If card board fails, both limits are null.
    ///
    /// events lists the five newest SINCE YOU LEFT rows across all
    /// events, each with time and text.
    ///
    /// problems lists faults, any questions: or cards: line for a
    /// failed card read, and a git: line when git fails to check a
    /// card's branch.
    ///
    /// away_since is the time from away.json, such as
    /// 2026-12-14T17:51:00+00:00, or null.
    ///
    /// cards lists each active and in-review card, then the first 20
    /// todo cards with ready cards first. With --todo, it lists every
    /// todo card.
    ///
    /// todo has count, ready, queued and items. queued is 0 until a
    /// pickup queue exists. count and ready cover all todo cards. items
    /// has at most 20 listed card keys, or every key with --todo. ready
    /// counts cards whose readiness is ready.
    ///
    /// blocked_count and draft_count count blocked and draft cards,
    /// which cards does not list.
    ///
    /// proposals_count is the number of proposal waits in waits.
    ///
    /// pending_approvals lists each pending request with ref, id,
    /// summary, session and time_left.
    ///
    /// A todo card's facts come from card list, so the read does not
    /// call card show for it. The read still gets the note of a todo
    /// card named by a session, parked record or report.
    ///
    /// Card fields:
    ///
    /// key, project and title hold the card key, project and title.
    ///
    /// stage holds card's word, such as in-review.
    ///
    /// readiness is ready, waiting_on, needs_criteria, in_progress,
    /// in_review or blocked_external.
    ///
    /// waiting_on is the key or text of depends_on that the card waits
    /// on. It is null unless readiness is waiting_on.
    ///
    /// next is the next step, worked out on each read. It can be
    /// approve_request, answer_question, check_stalled,
    /// resolve_conflict, reapprove_card, review_refinement, review_pr,
    /// fix_ci, rebase_pr, wait_worker, start_worker, pick_up,
    /// wait_card, add_criteria or wait_external. No read gives
    /// reapprove_card yet. A draft with a waiting proposal gets
    /// review_refinement, with the detail review in /qg. Readers show
    /// unknown words as text.
    ///
    /// next_detail describes the step, such as PR #336 fails, PR #336,
    /// behind, waits on DEMO-1 or conflict (1 file), binary, or is
    /// null. For review_pr without an open pull
    /// request, it holds the hub's free-text next note.
    ///
    /// needs_owner is true when the step belongs to the user.
    ///
    /// work_summary is a worker status line, else the first todo
    /// criterion, else null.
    ///
    /// merge_tree is behind or conflict (2 files) for a card whose
    /// branch is behind the default branch or conflicts with it, else
    /// null.
    ///
    /// Pending request fields:
    ///
    /// ref is the short name from hub requests, such as A0016cd.
    ///
    /// id is the request ID.
    ///
    /// summary is the repository and action, such as app #20 merge.
    ///
    /// session is the name of the running session that filed the
    /// request, or null when no running session did.
    ///
    /// time_left is time until expiry, such as 3h12m, or null when the
    /// hub cannot read when the request last changed.
    ///
    /// Element IDs from --dump and --send:
    ///
    /// status is the first screen's top line.
    ///
    /// fault:N is a fault row.
    ///
    /// block:SLUG is a block heading. SLUG is waiting, since, active,
    /// review or queue. QUEUE has only block:queue because it has no
    /// rows or fold row.
    ///
    /// SLUG:N is a block row. more:SLUG is a block fold row.
    ///
    /// chosen is the chosen row. A tap on a row does what Enter does.
    ///
    /// open:SLUG is on the bottom line. Page 4 uses machine.
    ///
    /// help is on the bottom line.
    ///
    /// group:ready, group:waiting-on-dep, group:refinements and
    /// group:draft are page 6 headings. more:ready,
    /// more:waiting-on-dep, more:refinements and more:draft are its
    /// + N more rows.
    ///
    /// card:KEY is a page 6 card row, such as card:DEMO-KB-007.
    ///
    /// Page 6's filter and sort have no element ID. Read them from
    /// lines[0], the JSON's top line.
    ///
    /// A row hidden by a fold row has its page key as the step that
    /// shows it, such as press 3. A row scrolled off is hidden with
    /// press pageup or press pagedown, as on list pages.
    ///
    /// Exit 2, a hub: line with the reason: --send could not follow the
    /// step.
    ///
    /// Exit 3, no board listens; start hub board --listen: --send had
    /// no listening board.
    ///
    /// Exit 2, an error: line: --todo was used without --json, or with
    /// --print, --dump, --control, --listen or --send.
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
            Command::Groom { .. } => "groom",
            Command::Proposal { .. } => "proposal",
            Command::Away { .. } => "away",
            Command::Back { .. } => "back",
            Command::Typed { .. } => "typed",
            Command::Week { .. } => "week",
            Command::Transcript { .. } => "transcript",
            Command::Usage { .. } => "usage",
            Command::Timeline { .. } => "timeline",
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
        | Command::Groom { .. }
        | Command::Proposal { .. }
        | Command::Away { .. }
        | Command::Back { .. }
        | Command::Typed { .. }
        | Command::Week { .. }
        | Command::Transcript { .. }
        | Command::Usage { .. }
        | Command::Timeline { .. }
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
    /// would show the wrong usage. `hub rules prune` has no example
    /// and is the one command left out.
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
                    orphans: false,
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
