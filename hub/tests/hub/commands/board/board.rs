//! Tests of `hub board`.

use std::fs::{self, File};
use std::io::Write;
use std::time::{Duration, SystemTime};

use hub::board::{self, Hubs, ScreenSize};
use hub::decisions::asking::run_ask_session;
use hub::external::cards::{CardBoardCounts, CardNote, LogLine, OpenItem, Stage};
use hub::external::herdr::{Agent, AgentStatus};
use hub::layout::needs_you::run_flag;
use hub::shared::proposals::{Proposal, ProposalKind, ProposalState, ProposalStore};
use hub::shared::{AgentName, HubError};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use crate::commands::{make_invocation, run_hub};
use crate::common::{ListedFacts, QUESTION, TestTools, make_agent, make_time_1830};

/// `hub board --print` draws one screen as text, and `--dump` gives its
/// elements as JSON. Agents read one form or the other, so swapped
/// flags hand them the wrong one.
#[test]
fn board_flags_pick_text_or_json() {
    let test_tools = TestTools::new();
    let invocation = make_invocation(&test_tools);
    for (flag, is_json_expected) in [("--print", false), ("--dump", true)] {
        let lines = run_hub(&invocation, &["board", flag]).unwrap();

        let is_json = serde_json::from_str::<Value>(&lines.join("\n")).is_ok();
        assert_eq!(is_json, is_json_expected, "{flag}: {lines:?}");
    }
}

/// The phone's screen size.
const PHONE: ScreenSize = ScreenSize {
    columns: 40,
    rows: 16,
};

/// Runs `board::control_board` with `steps` as its input, and returns
/// its result and each screen it printed.
fn control(test_tools: &TestTools, steps: &str) -> (Result<(), HubError>, Vec<Value>) {
    let mut output = Vec::new();
    let result = board::control_board(
        &test_tools.tools(),
        &Hubs::Given(test_tools.run_path()),
        &TimeZone::UTC,
        PHONE,
        &mut steps.as_bytes(),
        &mut output,
    );
    let screens = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    (result.map(|_| ()), screens)
}

/// Without a card vault every `Cards` call fails. The board must still
/// draw, with the failure as the first screen's first row, or the user
/// gets an error in place of the questions and sessions that wait.
#[test]
fn print_board_shows_card_failure_on_top() {
    let mut test_tools = TestTools::new();
    test_tools.cards.read_error = Some("card: no default vault".to_owned());

    let outcome = board::print_board(
        &test_tools.tools(),
        &Hubs::Given(test_tools.run_path()),
        &TimeZone::UTC,
        PHONE,
    )
    .unwrap();

    assert!(outcome.lines[1].starts_with("! questions: card: no"));
    assert!(outcome.lines[2].starts_with("! cards: card: no default"));
}

/// With no watcher, no report or stall alert reaches the phone, and a
/// stalled auto run waits all night. Both faults must lead the first
/// screen, where the user looks first, or the user finds out hours later. The
/// run is approved an hour ago, and its one card has no worker.
#[test]
fn print_board_shows_faults_on_top() {
    let mut test_tools = TestTools::new();
    let run = test_tools.path().join("herdr-hub.auto");
    fs::create_dir(&run).unwrap();
    let started = r#"{"at":"2026-11-12T08:00:00Z","event":"watch_started","hub":"auto-hub-3"}"#;
    fs::write(run.join("events.jsonl"), format!("{started}\n")).unwrap();
    let approved = Timestamp::now()
        .checked_sub(SignedDuration::from_mins(60))
        .unwrap()
        .to_zoned(TimeZone::UTC);
    let approved_text = format!(
        "# Auto run 3 approved\n\nApproved: {}\n\n# Auto run 3\n\n## Run\n\
         - DEMO-KB-001 demo: retry\n",
        approved.strftime("%Y-%m-%d %H:%M")
    );
    fs::write(run.join("approved.md"), approved_text).unwrap();
    test_tools
        .herdr
        .agents
        .push(make_agent("auto-hub-3", AgentStatus::Idle));
    let hubs = Hubs::Live(test_tools.path().to_owned());

    let outcome = board::print_board(&test_tools.tools(), &hubs, &TimeZone::UTC, PHONE).unwrap();

    let screen = outcome.lines.join("\n");
    assert!(
        outcome.lines[1].starts_with("! hub watcher stopped"),
        "{screen}"
    );
    assert!(
        outcome.lines[2].starts_with("! auto run 3 stalled"),
        "{screen}"
    );
}

/// A run folder of the hub `kanban-hub-1`, with that hub in Herdr.
fn add_hub_run(test_tools: &mut TestTools) {
    let run = test_tools.path().join("herdr-hub.kanban");
    fs::create_dir(&run).unwrap();
    let started = r#"{"at":"2026-11-12T08:00:00Z","event":"watch_started","hub":"kanban-hub-1"}"#;
    fs::write(run.join("events.jsonl"), format!("{started}\n")).unwrap();
    let hub = make_agent("kanban-hub-1", AgentStatus::Idle);
    test_tools.herdr.agents.push(hub);
}

/// A `faults.json` the watcher wrote `age` ago, with a fault of each
/// kind. Returns the held watch lock, which the caller keeps so that
/// only the file's age can say the watcher stopped.
fn save_faults_under_watch_lock(test_tools: &TestTools, age: SignedDuration) -> File {
    let watch_folder = test_tools.state_folder().join("hub");
    fs::create_dir_all(&watch_folder).unwrap();
    let watch_lock = File::create(watch_folder.join("watch.lock")).unwrap();
    watch_lock.lock().unwrap();
    let written_at = Timestamp::now().checked_sub(age).unwrap().to_string();
    let file = json!({
        "written_at": written_at,
        "faults": [
            {
                "id": "fault:not-listening:kanban-hub-1",
                "text": "kanban-hub-1 is not listening, 2 reports unread",
                "session": "kanban-hub-1",
            },
            {
                "id": "fault:orphans",
                "text": "2 tabs belong to no live hub",
                "session": null,
            },
            {
                "id": "fault:no-hub:DEMO-12",
                "text": "DEMO-12 PR #498 fails, no hub to fix it",
                "session": null,
            },
        ],
    });
    fs::write(watch_folder.join("faults.json"), file.to_string()).unwrap();
    watch_lock
}

/// A saved fault is the user's only sign that a hub stopped reading
/// its reports, so a fresh `faults.json` must reach both the red rows
/// and the wait list, with the dry run as the orphans fault's answer.
/// With no hub running it must still show, since a no-hub fault
/// matters most once the last hub ended. A file last written 4 minutes
/// ago is past the 3 minute limit, so the board must show a stopped
/// watcher in place of faults that may be long over.
#[test]
fn print_board_json_shows_only_fresh_faults() {
    let fresh_problems = json!([
        "kanban-hub-1 is not listening, 2 reports unread",
        "2 tabs belong to no live hub",
        "DEMO-12 PR #498 fails, no hub to fix it",
    ]);
    let fresh_waits = json!([
        [
            "fault:not-listening:kanban-hub-1",
            "fault",
            "go kanban-hub-1"
        ],
        ["fault:orphans", "fault", "hub clean --orphans --dry-run"],
        ["fault:no-hub:DEMO-12", "fault", "hub status"],
    ]);
    let cases = [
        (
            "fresh file",
            true,
            SignedDuration::ZERO,
            fresh_problems.clone(),
            fresh_waits.clone(),
        ),
        (
            "no hub running",
            false,
            SignedDuration::ZERO,
            fresh_problems,
            fresh_waits,
        ),
        (
            "stale file",
            true,
            SignedDuration::from_mins(4),
            json!(["hub watcher stopped"]),
            json!([["fault:watcher", "fault", "hub watch start"]]),
        ),
    ];
    for (name, hub_runs, age, problems, waits) in cases {
        let mut test_tools = TestTools::new();
        if hub_runs {
            add_hub_run(&mut test_tools);
        }
        let _watch_lock = save_faults_under_watch_lock(&test_tools, age);
        let hubs = Hubs::Live(test_tools.path().to_owned());

        let board = print_json_from(&test_tools, &hubs, false);

        let listed: Vec<Value> = board["waits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|wait| json!([wait["id"], wait["kind"], wait["answer_with"]]))
            .collect();
        assert_eq!(board["problems"], problems, "{name}");
        assert_eq!(json!(listed), waits, "{name}");
    }
}

/// The user opens the board from any shell, with no run folder named,
/// while two hubs work. A worker that reported to the second hub has
/// reported, so it must not wait on the user as one that never
/// reported. A card's open question shows in WAITING ON YOU, on its
/// card's row tagged `answer`, so the user knows which work it holds up.
#[test]
fn print_board_gathers_live_hubs_and_questions() {
    let mut test_tools = TestTools::new();
    for (folder, hub) in [
        ("herdr-hub.one", "kanban-hub-1"),
        ("herdr-hub.two", "auto-hub-2"),
    ] {
        let run = test_tools.path().join(folder);
        fs::create_dir(&run).unwrap();
        let started =
            format!(r#"{{"at":"2026-11-12T08:00:00Z","event":"watch_started","hub":"{hub}"}}"#);
        fs::write(run.join("events.jsonl"), started + "\n").unwrap();
    }
    let worker = "demo-kb-007-impl";
    fs::write(
        test_tools
            .path()
            .join(format!("herdr-hub.two/report-{worker}.md")),
        "DEMO-KB-007 is half done.",
    )
    .unwrap();
    for name in ["kanban-hub-1", "auto-hub-2", worker] {
        test_tools
            .herdr
            .agents
            .push(make_agent(name, AgentStatus::Idle));
    }
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Active);
    test_tools
        .cards
        .card_notes
        .insert("DEMO-KB-007".to_owned(), CardNote::default());
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-009".to_owned(), Stage::Todo);
    test_tools.cards.card_notes.insert(
        "DEMO-KB-009".to_owned(),
        CardNote {
            project: "Demo".to_owned(),
            open_questions: vec![OpenItem {
                number: 1,
                asked: Some("2026-11-24".parse().unwrap()),
                text: "Deploy tonight?".to_owned(),
                lines: Vec::new(),
            }],
            ..CardNote::default()
        },
    );
    let hubs = Hubs::Live(test_tools.path().to_owned());

    let outcome = board::print_board(&test_tools.tools(), &hubs, &TimeZone::UTC, PHONE).unwrap();

    let screen = outcome.lines.join("\n");
    let waiting = find_line_starting(&outcome.lines, "WAITING ON YOU");
    let row = &outcome.lines[waiting + 1];
    assert!(
        outcome.lines[waiting].starts_with("WAITING ON YOU  1 "),
        "{screen}"
    );
    assert!(row.starts_with(" DEMO-KB-009"), "{screen}");
    assert!(row.ends_with(" answer"), "{screen}");
}

/// The board judges sessions with the first running hub's run, but a
/// worker reports only to its own hub. A read in any running hub's run
/// must start the worker's 10 minutes, or the clean dialog offers to
/// close it the moment its hub reads its report.
#[test]
fn control_board_clean_counts_other_hubs_reads() {
    let mut test_tools = TestTools::new();
    let worker = "demo-kb-001-impl";
    for (folder, hub) in [
        ("herdr-hub.one", "kanban-hub-1"),
        ("herdr-hub.two", "auto-hub-2"),
    ] {
        let run = test_tools.path().join(folder);
        fs::create_dir(&run).unwrap();
        let started =
            format!(r#"{{"at":"2026-11-12T08:00:00Z","event":"watch_started","hub":"{hub}"}}"#);
        fs::write(run.join("events.jsonl"), started + "\n").unwrap();
        test_tools
            .herdr
            .agents
            .push(make_agent(hub, AgentStatus::Idle));
    }
    let two = test_tools.path().join("herdr-hub.two");
    let archive = format!("report-{worker}.2214.read");
    fs::write(two.join(&archive), "PR opened.\n").unwrap();
    let read_at = Timestamp::now()
        .checked_sub(SignedDuration::from_mins(5))
        .unwrap();
    let read = json!({"at": read_at, "event": "read", "name": worker, "archive": archive});
    let mut log = File::options()
        .append(true)
        .open(two.join("events.jsonl"))
        .unwrap();
    writeln!(log, "{read}").unwrap();
    let plain_folder = test_tools.path().to_owned();
    test_tools.herdr.agents.push(Agent {
        folders: vec![plain_folder],
        ..make_agent(worker, AgentStatus::Idle)
    });
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-001".to_owned(), Stage::Done);
    test_tools
        .cards
        .card_notes
        .insert("DEMO-KB-001".to_owned(), CardNote::default());
    let mut output = Vec::new();

    board::control_board(
        &test_tools.tools(),
        &Hubs::Live(test_tools.path().to_owned()),
        &TimeZone::UTC,
        PHONE,
        &mut "press c\n".as_bytes(),
        &mut output,
    )
    .unwrap();

    let screens: Vec<Value> = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(screens[1]["page"], "list", "{:#?}", screens[1]["lines"]);
}

/// A worker sits idle in Herdr between steps, yet a status file it
/// wrote lately shows it is at work. Its card must count as working
/// then, or work in progress looks stuck. A status file older than 30
/// minutes must not keep a stopped card working.
#[test]
fn print_board_counts_working_from_fresh_status() {
    let mut test_tools = TestTools::new();
    let worker = "demo-kb-007-impl";
    let run = test_tools.run_path();
    fs::write(run.join(format!("report-{worker}.md")), "Half done.").unwrap();
    let status = run.join(format!("status-{worker}.md"));
    fs::write(&status, "Step 2 of 3 is built.\n").unwrap();
    test_tools
        .herdr
        .agents
        .push(make_agent(worker, AgentStatus::Idle));
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Active);
    test_tools
        .cards
        .card_notes
        .insert("DEMO-KB-007".to_owned(), CardNote::default());
    let cases = [
        ("fresh", 0, "ACTIVE  1 · 1 working"),
        ("stale", 31, "ACTIVE  1 · 0 working"),
    ];

    for (case_name, minutes_ago, expected) in cases {
        let written = SystemTime::now() - Duration::from_secs(minutes_ago * 60);
        let file = File::options().write(true).open(&status).unwrap();
        file.set_modified(written).unwrap();

        let outcome = board::print_board(
            &test_tools.tools(),
            &Hubs::Given(run.clone()),
            &TimeZone::UTC,
            PHONE,
        )
        .unwrap();

        let screen = outcome.lines.join("\n");
        let found = outcome.lines.iter().any(|line| line.starts_with(expected));
        assert!(found, "{case_name}: {screen}");
    }
}

/// Research cards skip the active limit, so `card board` leaves them
/// out of its active count. The ACTIVE row must use that count, or it
/// shows active over its limit while `card board` and `hub status`
/// show it within.
#[test]
fn print_board_active_uses_card_board_count() {
    let mut test_tools = TestTools::new();
    for key in ["DEMO-KB-001", "DEMO-KB-002"] {
        test_tools
            .cards
            .stages
            .insert(key.to_owned(), Stage::Active);
        test_tools
            .cards
            .card_notes
            .insert(key.to_owned(), CardNote::default());
    }
    test_tools.cards.board = Some(CardBoardCounts {
        active: 1,
        in_review: 0,
        active_limit: 8,
        in_review_limit: 6,
    });

    let outcome = board::print_board(
        &test_tools.tools(),
        &Hubs::Given(test_tools.run_path()),
        &TimeZone::UTC,
        PHONE,
    )
    .unwrap();

    let screen = outcome.lines.join("\n");
    let expected = "ACTIVE  1, max 8 · 0 working";
    let found = outcome.lines.iter().any(|line| line.starts_with(expected));
    assert!(found, "{screen}");
}

/// A `notes.md` entry from `ago` before now, under its UTC day's
/// heading, such as `## 2026-11-15` and `- 0905 TEXT`.
fn format_note_entry(ago: SignedDuration, text: &str) -> String {
    let at = Timestamp::now()
        .checked_sub(ago)
        .unwrap()
        .to_zoned(TimeZone::UTC);
    format!(
        "## {}\n- {} {text}\n",
        at.strftime("%F"),
        at.strftime("%H%M")
    )
}

/// `--print` and `--control` show an agent what the user would see, so
/// SINCE YOU LEFT must start at the time the live board saved, and the
/// top line must say how long the user was away. A board that skipped the saved
/// time would show the agent old news as new.
#[test]
fn print_board_away_starts_at_saved_time() {
    let test_tools = TestTools::new();
    let notes = format_note_entry(SignedDuration::from_mins(120), "parked old-search")
        + &format_note_entry(SignedDuration::from_mins(30), "launched api-build");
    fs::write(test_tools.run_path().join("notes.md"), notes).unwrap();
    let seen = Timestamp::now()
        .checked_sub(SignedDuration::from_mins(90))
        .unwrap();
    let hub_state = test_tools.state_folder().join("hub");
    fs::create_dir_all(&hub_state).unwrap();
    fs::write(hub_state.join("board-seen"), format!("{seen}\n")).unwrap();

    let outcome = board::print_board(
        &test_tools.tools(),
        &Hubs::Given(test_tools.run_path()),
        &TimeZone::UTC,
        PHONE,
    )
    .unwrap();

    let screen = outcome.lines.join("\n");
    let since = find_line_starting(&outcome.lines, "SINCE YOU LEFT");
    assert!(outcome.lines[0].starts_with("away 1h30m · "), "{screen}");
    assert!(outcome.lines[since].contains("  1 card "), "{screen}");
    assert!(
        outcome.lines[since + 1].ends_with(" launched api-build"),
        "{screen}"
    );
}

/// A running hub with a note from 20 minutes ago, and a gone hub, which
/// Herdr no longer lists, with a note from 40 minutes ago that names a
/// done card.
fn make_live_and_gone_hubs(test_tools: &mut TestTools) -> Hubs {
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-001".to_owned(), Stage::Done);
    let runs = [
        ("herdr-hub.live", "kanban-hub-2", 20, "launched api-build"),
        (
            "herdr-hub.gone",
            "kanban-hub-1",
            40,
            "parked old-search (DEMO-KB-001 in-review)",
        ),
    ];
    for (folder, hub, minutes_ago, note) in runs {
        let run = test_tools.path().join(folder);
        fs::create_dir(&run).unwrap();
        let started =
            format!(r#"{{"at":"2026-11-12T08:00:00Z","event":"watch_started","hub":"{hub}"}}"#);
        fs::write(run.join("events.jsonl"), started + "\n").unwrap();
        let entry = format_note_entry(SignedDuration::from_mins(minutes_ago), note);
        fs::write(run.join("notes.md"), entry).unwrap();
    }
    test_tools
        .herdr
        .agents
        .push(make_agent("kanban-hub-2", AgentStatus::Idle));
    Hubs::Live(test_tools.path().to_owned())
}

/// With no saved visit time, SINCE YOU LEFT shows the newest events of
/// the running hubs only. A hub that ended long ago must not fill the
/// block with old news.
#[test]
fn print_board_skips_gone_hubs_until_saved() {
    let mut test_tools = TestTools::new();
    let hubs = make_live_and_gone_hubs(&mut test_tools);

    let unsaved = board::print_board(&test_tools.tools(), &hubs, &TimeZone::UTC, PHONE).unwrap();

    let screen = unsaved.lines.join("\n");
    let since = find_line_starting(&unsaved.lines, "SINCE YOU LEFT");
    assert!(
        unsaved.lines[since].starts_with("SINCE YOU LEFT  newest "),
        "{screen}"
    );
    assert!(
        unsaved.lines[since + 1].ends_with(" launched api-build"),
        "{screen}"
    );
    assert!(unsaved.lines[since + 2].starts_with("ACTIVE"), "{screen}");
}

/// A hub that ended, or handed off to a hub in a new run folder, is gone
/// from Herdr, but what it did while the user was away is still news.
/// Once a board saved a time, SINCE YOU LEFT counts the gone hub's
/// notes beside the running hub's. The gone hub's note names a card, so it
/// gets a row of its own.
#[test]
fn print_board_counts_gone_hubs_once_saved() {
    let mut test_tools = TestTools::new();
    let hubs = make_live_and_gone_hubs(&mut test_tools);
    let seen = Timestamp::now()
        .checked_sub(SignedDuration::from_mins(60))
        .unwrap();
    let hub_state = test_tools.state_folder().join("hub");
    fs::create_dir_all(&hub_state).unwrap();
    fs::write(hub_state.join("board-seen"), format!("{seen}\n")).unwrap();

    let saved = board::print_board(&test_tools.tools(), &hubs, &TimeZone::UTC, PHONE).unwrap();

    let screen = saved.lines.join("\n");
    let since = find_line_starting(&saved.lines, "SINCE YOU LEFT");
    assert!(saved.lines[since].contains("  2 cards "), "{screen}");
    assert!(
        saved.lines[since + 1].ends_with(" launched api-build"),
        "{screen}"
    );
    assert_eq!(saved.lines[since + 2], "   + 1 finished", "{screen}");
}

/// With no hub running, as on a fresh login, the board must still draw,
/// and WAITING ON YOU must say no hub runs. An error there leaves the
/// user with no board at all, and `nothing waits on you` would be
/// false, since no hub can ask yet.
#[test]
fn print_board_hubless_says_no_hub_running() {
    let test_tools = make_tools_with_todo_card();
    let hubs = Hubs::Live(test_tools.path().to_owned());

    let outcome = board::print_board(&test_tools.tools(), &hubs, &TimeZone::UTC, PHONE).unwrap();

    let waiting = find_line_starting(&outcome.lines, "WAITING ON YOU");
    assert_eq!(outcome.lines[waiting + 1], " no hub running");
}

/// Returns the index of the first of `lines` that starts with `start`.
fn find_line_starting(lines: &[String], start: &str) -> usize {
    let found = lines.iter().position(|line| line.starts_with(start));
    found.unwrap_or_else(|| panic!("no line starts with {start}: {lines:#?}"))
}

/// The one criterion in the note of `make_tools_with_todo_card`.
const CRITERION: &str = "- [ ] A failed upload retries.";

/// A hub with one card ready to start, DEMO-KB-007, whose note holds
/// `CRITERION`.
fn make_tools_with_todo_card() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Todo);
    test_tools.cards.card_notes.insert(
        "DEMO-KB-007".to_owned(),
        CardNote {
            title: "Retry failed uploads".to_owned(),
            criteria: vec![CRITERION.to_owned()],
            ..CardNote::default()
        },
    );
    test_tools.cards.listed_facts.insert(
        "DEMO-KB-007".to_owned(),
        ListedFacts {
            first_criterion: "A failed upload retries.".to_owned(),
            depends_on: Vec::new(),
        },
    );
    test_tools
}

/// An agent checks the board by tapping what the user taps. Each step
/// must print the screen it leads to, or the agent reports a screen the
/// user never sees.
#[test]
fn control_board_prints_screen_after_each_step() {
    let test_tools = make_tools_with_todo_card();

    let steps = "tap block:queue\ntap card:DEMO-KB-007\npress q\npress q\npress q\n";
    let (result, screens) = control(&test_tools, steps);

    result.unwrap();
    let pages: Vec<(&str, &str)> = screens
        .iter()
        .map(|screen| {
            let step = screen["step"].as_str().unwrap_or("first");
            (step, screen["page"].as_str().unwrap())
        })
        .collect();
    let expected = [
        ("first", "list"),
        ("tap block:queue", "list"),
        ("tap card:DEMO-KB-007", "details"),
        ("press q", "list"),
        ("press q", "list"),
        ("press q", "quit"),
    ];
    assert_eq!(pages, expected);
}

/// The hub's read skips the notes of cards ready to start, so
/// opening one must read its note. Otherwise the details page shows
/// no criteria and the user cannot tell what the card has to do.
#[test]
fn control_board_open_card_reads_unread_note() {
    let test_tools = make_tools_with_todo_card();

    let steps = "press 6\ntap card:DEMO-KB-007\n";
    let (result, screens) = control(&test_tools, steps);

    result.unwrap();
    let details = &screens[2]["lines"];
    assert!(
        details
            .as_array()
            .unwrap()
            .contains(&Value::from(CRITERION))
    );
}

/// Opening a card's page shows its timeline under `TIMELINE`, and only
/// its lines. A page that showed no lines, or also said `nothing in the
/// last 7 days`, would mislead the user.
#[test]
fn control_board_open_card_shows_timeline() {
    let mut test_tools = make_tools_with_todo_card();
    // `control_board` uses the real clock, so the Log line is of today.
    let today = Timestamp::now().to_zoned(TimeZone::UTC).date();
    let note = test_tools.cards.card_notes.get_mut("DEMO-KB-007").unwrap();
    note.log.push(LogLine {
        day: today,
        text: "active: by worker-1".to_owned(),
    });

    let steps = "press 6\ntap card:DEMO-KB-007\n";
    let (result, screens) = control(&test_tools, steps);

    result.unwrap();
    let details = screens[2]["lines"].as_array().unwrap();
    let logged = Value::from(format!("{today}       active: by worker-1"));
    let start = details.iter().position(|line| line == "TIMELINE");
    let start = start.expect("details page has a TIMELINE block");
    let block = &details[start..start + 3];
    let want = [Value::from("TIMELINE"), logged, Value::from("")];
    assert_eq!(block, want, "got {details:?}");
}

/// An agent driving the board with `--control` must not start a card,
/// so s on a todo card's page says why. Without that line the agent
/// sees nothing happen and cannot tell a refusal from a slow read.
#[test]
fn control_board_s_explains_why_nothing_starts() {
    let test_tools = make_tools_with_todo_card();

    let steps = "tap block:queue\ntap card:DEMO-KB-007\npress s\n";
    let (result, screens) = control(&test_tools, steps);

    result.unwrap();
    let details = screens[3]["lines"].as_array().unwrap();
    let refusal = Value::from("a start runs only on the live board");
    assert!(details.contains(&refusal), "got {details:?}");
    assert!(test_tools.herdr.started.borrow().is_empty());
}

/// An agent that taps an id the screen does not show must learn which
/// step failed. Going on would show it screens that follow from a tap
/// that never happened.
#[test]
fn control_board_stops_at_unknown_id() {
    let test_tools = TestTools::new();

    let (result, screens) = control(&test_tools, "press j\ntap card:DEMO-KB-404\npress q\n");

    let error = result.unwrap_err();
    assert_eq!(
        error.to_string(),
        "line 2: the screen shows no card:DEMO-KB-404"
    );
    assert_eq!(error.exit_code(), 2);
    assert_eq!(screens.len(), 2);
}

/// The first screen's IN REVIEW heading says how many pull requests
/// fail a check, by the `prs` tool's rule, so the user sees a broken
/// one without opening page 5. A pull request with no checks yet, or
/// with a check still running, has not failed, so it must not raise
/// the count.
#[test]
fn print_board_counts_failing_prs_in_review() {
    let test_tools = TestTools::new();
    let make_pr = |number: u64, checks: Value| {
        json!({
            "number": number,
            "title": "Demo change",
            "repository": {"nameWithOwner": "demo/app"},
            "statusCheckRollup": checks,
        })
    };
    let check_run = |status: &str, conclusion: Option<&str>| json!([{"__typename": "CheckRun", "status": status, "conclusion": conclusion}]);
    let list = json!({"pullRequests": [
        make_pr(1, check_run("COMPLETED", Some("SUCCESS"))),
        make_pr(2, check_run("COMPLETED", Some("FAILURE"))),
        make_pr(3, check_run("IN_PROGRESS", None)),
        make_pr(4, Value::Null),
    ]});
    fs::create_dir_all(test_tools.pr_list.parent().unwrap()).unwrap();
    fs::write(&test_tools.pr_list, list.to_string()).unwrap();

    let outcome = board::print_board(
        &test_tools.tools(),
        &Hubs::Given(test_tools.run_path()),
        &TimeZone::UTC,
        PHONE,
    )
    .unwrap();

    let screen = outcome.lines.join("\n");
    let review = find_line_starting(&outcome.lines, "IN REVIEW");
    assert!(
        outcome.lines[review].starts_with("IN REVIEW  0 · 1 PR fails "),
        "{screen}"
    );
}

/// Runs `board::print_board_json` on one run and returns its one line,
/// parsed.
fn print_json(test_tools: &TestTools) -> Value {
    print_json_from(test_tools, &Hubs::Given(test_tools.run_path()), false)
}

/// Runs `board::print_board_json` for `hubs` and returns its one line,
/// parsed. `every_todo` stands for the `--todo` flag.
fn print_json_from(test_tools: &TestTools, hubs: &Hubs, every_todo: bool) -> Value {
    let outcome =
        board::print_board_json(&test_tools.tools(), hubs, &TimeZone::UTC, every_todo).unwrap();
    assert_eq!(outcome.lines.len(), 1, "{:?}", outcome.lines);
    serde_json::from_str(&outcome.lines[0]).unwrap()
}

/// Doubles where card `key` is active and holds `questions`.
fn add_card_with_questions(test_tools: &mut TestTools, key: &str, questions: Vec<OpenItem>) {
    test_tools
        .cards
        .stages
        .insert(key.to_owned(), Stage::Active);
    test_tools.cards.card_notes.insert(
        key.to_owned(),
        CardNote {
            title: "Keep the log folder small".to_owned(),
            open_questions: questions,
            ..CardNote::default()
        },
    );
}

/// Returns open question Q`number`, asked on `asked` or typed by hand
/// when it is `None`, with `lines` after its title.
fn make_question(number: u32, asked: Option<&str>, lines: &[&str]) -> OpenItem {
    OpenItem {
        number,
        asked: asked.map(|day| day.parse().unwrap()),
        text: format!("Question {number}?"),
        lines: lines.iter().map(|line| (*line).to_owned()).collect(),
    }
}

/// The Pi hub's answer screen draws a question from its text, its
/// choices' labels and texts, and the recommended label alone. A part
/// put in the wrong place shows the user a wrong choice, or marks
/// none, so each form workers write must split the way `hub answer`
/// reads it.
#[test]
fn board_json_splits_each_question_form() {
    let cases = [
        (
            "labelled-drops-depends-on",
            vec![
                "The folder grew to 40 GB.",
                "- A: keep them",
                "- B: delete them each night",
                "Recommended: B, since nobody reads them.",
                "If no reply: keep them.",
                "Depends on: DEMO-KB-002",
            ],
            json!({
                "text": ["The folder grew to 40 GB."],
                "choices": [
                    {"label": "A", "text": "keep them"},
                    {"label": "B", "text": "delete them each night"},
                ],
                "recommended": "B",
                "recommended_why": "since nobody reads them.",
                "if_no_reply": "keep them.",
            }),
        ),
        (
            "continuation",
            vec![
                "Pick one.",
                "- A: keep them",
                "  on the old disk",
                "- B: delete them",
                "Recommended: A",
                "If no reply: A.",
            ],
            json!({
                "text": ["Pick one."],
                "choices": [
                    {"label": "A", "text": "keep them on the old disk"},
                    {"label": "B", "text": "delete them"},
                ],
                "recommended": "A",
                "recommended_why": "",
                "if_no_reply": "A.",
            }),
        ),
        (
            "unlabelled-dash-stays-text",
            vec![
                "Pick one.",
                "- see the PR first",
                "- A. merge",
                "- B. wait",
                "Recommended: B",
                "If no reply: B.",
            ],
            json!({
                "text": ["Pick one.", "- see the PR first"],
                "choices": [
                    {"label": "A", "text": "merge"},
                    {"label": "B", "text": "wait"},
                ],
                "recommended": "B",
                "recommended_why": "",
                "if_no_reply": "B.",
            }),
        ),
        (
            "lowercase-recommended",
            vec![
                "Pick one.",
                "- A. merge",
                "- B. wait",
                "Recommended: b",
                "If no reply: A.",
            ],
            json!({
                "text": ["Pick one."],
                "choices": [
                    {"label": "A", "text": "merge"},
                    {"label": "B", "text": "wait"},
                ],
                "recommended": "B",
                "recommended_why": "",
                "if_no_reply": "A.",
            }),
        ),
        (
            "numbered",
            vec![
                "Which size?",
                "- 1) small",
                "- 2) large",
                "Recommended: 2",
                "If no reply: 1.",
            ],
            json!({
                "text": ["Which size?"],
                "choices": [
                    {"label": "1", "text": "small"},
                    {"label": "2", "text": "large"},
                ],
                "recommended": "2",
                "recommended_why": "",
                "if_no_reply": "1.",
            }),
        ),
        (
            "recommends-no-label",
            vec![
                "Which size?",
                "- A. small",
                "- B. large",
                "Recommended: the smaller one",
                "If no reply: A.",
            ],
            json!({
                "text": ["Which size?"],
                "choices": [
                    {"label": "A", "text": "small"},
                    {"label": "B", "text": "large"},
                ],
                "recommended": null,
                "recommended_why": "the smaller one",
                "if_no_reply": "A.",
            }),
        ),
    ];

    for (case_name, lines, expected) in cases {
        let mut test_tools = TestTools::new();
        let question = make_question(1, Some("2026-11-24"), &lines);
        add_card_with_questions(&mut test_tools, "DEMO-KB-007", vec![question]);

        let reply = print_json(&test_tools);

        let question = &reply["questions"][0];
        let parts: serde_json::Map<String, Value> = expected
            .as_object()
            .unwrap()
            .keys()
            .map(|field| (field.clone(), question[field].clone()))
            .collect();
        assert_eq!(Value::Object(parts), expected, "{case_name}");
    }
}

/// The answer screen opens on the first question, so the newest must
/// come first and a hand-typed one, with no date, last. Each keeps its
/// card's own number, since `hub answer KEY Qn` saves to that number.
#[test]
fn board_json_lists_card_numbers_newest_first() {
    let mut test_tools = TestTools::new();
    add_card_with_questions(
        &mut test_tools,
        "DEMO-KB-007",
        vec![
            make_question(3, Some("2026-11-20"), &[]),
            make_question(5, Some("2026-11-24"), &[]),
        ],
    );
    add_card_with_questions(
        &mut test_tools,
        "DEMO-KB-009",
        vec![
            make_question(1, Some("2026-11-24"), &[]),
            make_question(2, None, &[]),
        ],
    );

    let reply = print_json(&test_tools);

    let order: Vec<(&str, u64, &Value)> = reply["questions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|question| {
            let key = question["key"].as_str().unwrap();
            let number = question["card_number"].as_u64().unwrap();
            (key, number, &question["asked_on"])
        })
        .collect();
    assert_eq!(
        order,
        [
            ("DEMO-KB-007", 5, &json!("2026-11-24")),
            ("DEMO-KB-009", 1, &json!("2026-11-24")),
            ("DEMO-KB-007", 3, &json!("2026-11-20")),
            ("DEMO-KB-009", 2, &Value::Null),
        ]
    );
}

/// The answer screen heads a question with its card's title, so the
/// user knows which work it holds up. The title must come from the
/// question's own card, not the first card listed.
#[test]
fn board_json_question_carries_its_card_title() {
    let mut test_tools = TestTools::new();
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-001".to_owned(), Stage::Active);
    test_tools.cards.card_notes.insert(
        "DEMO-KB-001".to_owned(),
        CardNote {
            title: "Faster search".to_owned(),
            ..CardNote::default()
        },
    );
    add_card_with_questions(
        &mut test_tools,
        "DEMO-KB-007",
        vec![make_question(1, Some("2026-11-24"), &[])],
    );

    let reply = print_json(&test_tools);

    let question = &reply["questions"][0];
    assert_eq!(question["key"], "DEMO-KB-007");
    assert_eq!(question["card_title"], "Keep the log folder small");
}

/// The answer screen shows an item's state only through `text`. A held
/// pick's text starts with the choice the work went ahead on, or the
/// user answers with no sign of it.
#[test]
fn board_json_text_names_held_pick() {
    let mut test_tools = TestTools::new();
    add_card_with_questions(
        &mut test_tools,
        "DEMO-KB-007",
        vec![make_question(
            5,
            Some("2026-11-24"),
            &["Held: data-shape", "Pick: B", "- B. Split it"],
        )],
    );

    let reply = print_json(&test_tools);

    assert_eq!(
        reply["questions"][0]["text"][0],
        "Went ahead on B. Waits for you: data-shape."
    );
}

/// The Pi hub's strip shows SINCE YOU LEFT's five newest rows, each a
/// card named by its newest event. A card listed twice, or by an older
/// event, shows the user stale news. Here DEMO-KB-001 has two events
/// and DEMO-KB-006, the sixth card, is too old to show.
#[test]
fn board_json_lists_newest_event_per_card() {
    let mut test_tools = TestTools::new();
    for number in 1..=6 {
        let key = format!("DEMO-KB-00{number}");
        test_tools.cards.stages.insert(key.clone(), Stage::Active);
        test_tools.cards.card_notes.insert(
            key,
            CardNote {
                title: format!("Card {number}"),
                ..CardNote::default()
            },
        );
    }
    let notes = [
        (10, "parked demo-kb-001-build (DEMO-KB-001 in-review)"),
        (20, "started demo-kb-002-build (w2) from brief.md"),
        (30, "started demo-kb-003-build (w3) from brief.md"),
        (40, "started demo-kb-004-build (w4) from brief.md"),
        (50, "started demo-kb-005-build (w5) from brief.md"),
        (60, "started demo-kb-006-build (w6) from brief.md"),
        (70, "started demo-kb-001-build (w1) from brief.md"),
    ]
    .map(|(minutes_ago, text)| format_note_entry(SignedDuration::from_mins(minutes_ago), text))
    .concat();
    fs::write(test_tools.run_path().join("notes.md"), notes).unwrap();

    let reply = print_json(&test_tools);

    let texts: Vec<&str> = reply["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        texts,
        [
            "DEMO-KB-001 Card 1: finished",
            "DEMO-KB-002 Card 2: new worker",
            "DEMO-KB-003 Card 3: new worker",
            "DEMO-KB-004 Card 4: new worker",
            "DEMO-KB-005 Card 5: new worker",
        ]
    );
}

/// The Pi hub's strip shows the same numbers as the board's headings.
/// A strip that disagrees with the board makes the user doubt both.
/// WAITING ON YOU counts rows, so three questions on one card count
/// once, and a blocked session with no card counts as its own row.
/// ACTIVE shows `card board`'s count, which here is more than the
/// board lists.
#[test]
fn board_json_counts_match_board_headings() {
    let mut test_tools = TestTools::new();
    add_card_with_questions(
        &mut test_tools,
        "DEMO-KB-001",
        vec![
            make_question(1, Some("2026-11-24"), &[]),
            make_question(2, Some("2026-11-24"), &[]),
            make_question(3, Some("2026-11-24"), &[]),
        ],
    );
    add_card_with_questions(
        &mut test_tools,
        "DEMO-KB-002",
        vec![make_question(1, Some("2026-11-24"), &[])],
    );
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-002".to_owned(), Stage::Todo);
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-003".to_owned(), Stage::InReview);
    test_tools
        .herdr
        .agents
        .push(make_agent("docs-fix", AgentStatus::Blocked));
    test_tools.cards.board = Some(CardBoardCounts {
        active: 2,
        in_review: 1,
        active_limit: 8,
        in_review_limit: 6,
    });
    let failing = json!({"pullRequests": [{
        "number": 2,
        "title": "Demo change",
        "repository": {"nameWithOwner": "demo/app"},
        "statusCheckRollup": [{"__typename": "CheckRun", "status": "COMPLETED", "conclusion": "FAILURE"}],
    }]});
    fs::create_dir_all(test_tools.pr_list.parent().unwrap()).unwrap();
    fs::write(&test_tools.pr_list, failing.to_string()).unwrap();

    let reply = print_json(&test_tools);
    let screen = board::print_board(
        &test_tools.tools(),
        &Hubs::Given(test_tools.run_path()),
        &TimeZone::UTC,
        ScreenSize {
            columns: 40,
            rows: 40,
        },
    )
    .unwrap()
    .lines;

    let counts = json!({
        "active": reply["active"],
        "in_review": reply["in_review"],
    });
    assert_eq!(
        counts,
        json!({
            "active": {"count": 2, "limit": 8, "working": 0},
            "in_review": {"count": 1, "limit": 6, "failing": 1},
        })
    );
    assert_eq!(reply["questions"].as_array().unwrap().len(), 4);
    let text = screen.join("\n");
    for heading in [
        "WAITING ON YOU  3 ",
        "ACTIVE  2, max 8 · 0 working ",
        "IN REVIEW  1, max 6 · 1 PR fails ",
    ] {
        let found = screen.iter().any(|line| line.starts_with(heading));
        assert!(found, "{heading}: {text}");
    }
}

/// The strip shows two numbers, the questions and the sessions that
/// wait in their tabs, and the user opens a tab for each session it
/// counts. A session that waits only on its card's question is counted
/// by that question, and one that never reported is not the user's to
/// open, so the reply lists neither.
#[test]
fn board_json_lists_only_tab_waits() {
    let mut test_tools = TestTools::new();
    add_card_with_questions(
        &mut test_tools,
        "DEMO-KB-001",
        vec![make_question(1, Some("2026-11-24"), &[])],
    );
    add_card_with_questions(&mut test_tools, "DEMO-KB-002", Vec::new());
    let marked = Agent {
        marked: true,
        ..make_agent("docs-fix", AgentStatus::Idle)
    };
    test_tools.herdr.agents.extend([
        make_agent("build-fix", AgentStatus::Blocked),
        marked,
        // Waits only on its card's open question.
        make_agent("demo-kb-001-impl", AgentStatus::Idle),
        // Never reported.
        make_agent("demo-kb-002-impl", AgentStatus::Idle),
    ]);

    let reply = print_json(&test_tools);

    assert_eq!(
        reply["waiting_sessions"],
        json!([
            {"name": "build-fix", "why": "blocked"},
            {"name": "docs-fix", "why": "needs you"},
        ])
    );
    assert_eq!(reply["questions"].as_array().unwrap().len(), 1);
}

/// When `card` fails, no question can be listed, yet the read must
/// still print. The failure must show in `problems`, or the strip says
/// nothing waits on the user when it cannot know.
#[test]
fn board_json_card_failure_becomes_problem() {
    let mut test_tools = TestTools::new();
    test_tools.cards.read_error = Some("card: no default vault".to_owned());

    let reply = print_json(&test_tools);

    assert_eq!(reply["questions"], json!([]));
    let first_problem = reply["problems"][0].as_str().unwrap();
    assert!(first_problem.starts_with("questions: card:"), "{reply}");
}

/// The Pi hub's strip reads the away state from `away_since`, which
/// must carry the saved text unchanged.
#[test]
fn board_json_carries_away_since() {
    let test_tools = TestTools::new();
    test_tools.save_away_sample("away.json");

    let board = print_json(&test_tools);

    assert_eq!(board["away_since"], "2026-12-14T17:51:00+00:00");
}

/// `/q` answers a session question from this reply alone. Without its
/// choices and recommendation the phone shows a title the user cannot
/// answer with a key.
#[test]
fn board_json_splits_each_session_question() {
    let mut test_tools = TestTools::new();
    test_tools
        .herdr
        .agents
        .push(make_agent("docs-fix", AgentStatus::Idle));
    let name: AgentName = "docs-fix".parse().unwrap();
    run_ask_session(
        &test_tools.tools(),
        &name,
        QUESTION,
        None,
        &make_time_1830(),
    )
    .unwrap();

    let reply = print_json(&test_tools);

    assert_eq!(
        reply["session_questions"],
        json!([{
            "id": "sq:1",
            "session": "docs-fix",
            "title": "Deploy tonight?",
            "text": ["Deploy the new model tonight?"],
            "choices": [
                {"label": "A", "text": "Deploy from the branch."},
                {"label": "B", "text": "Wait until you return."},
            ],
            "recommended": "A",
            "recommended_why": "since you test in the morning.",
            "if_no_reply": "B.",
        }])
    );
}

/// `session_questions` lists what `hub answer --wait` can answer, and it
/// refuses a flag's ID. A flag listed there is a question no answer ends.
#[test]
fn board_json_session_questions_skip_flags() {
    let mut test_tools = TestTools::new();
    test_tools
        .herdr
        .agents
        .push(make_agent("docs-fix", AgentStatus::Idle));
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_flag(
        &test_tools.tools(),
        Some(&name),
        "review the plan",
        true,
        None,
        &now,
    )
    .unwrap();
    run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap();

    let reply = print_json(&test_tools);

    let questions = reply["session_questions"].as_array().unwrap();
    assert_eq!(questions.len(), 1, "{questions:?}");
    assert_eq!(questions[0]["id"], "sq:1");
}

/// A board whose cards give five different steps: a question, a
/// failing check, a pending approval, a ready todo card and one that
/// waits on it. It also holds one blocked card and two drafts.
fn make_tools_with_sample_board() -> TestTools {
    let mut test_tools = TestTools::new();
    // Active, with a question and an idle worker that filed no request.
    add_card_with_questions(
        &mut test_tools,
        "DEMO-KB-001",
        vec![make_question(1, Some("2026-11-24"), &[])],
    );
    let stages = [
        ("DEMO-KB-002", Stage::InReview),
        ("DEMO-KB-003", Stage::Todo),
        ("DEMO-KB-004", Stage::Todo),
        ("DEMO-KB-005", Stage::Draft),
        ("DEMO-KB-006", Stage::Blocked),
        ("DEMO-KB-007", Stage::Active),
        ("DEMO-KB-008", Stage::Draft),
    ];
    for (key, stage) in stages {
        test_tools.cards.stages.insert(key.to_owned(), stage);
    }
    // In review, linked to the failing pull request demo/app #2.
    let in_review = CardNote {
        title: "Retry failed uploads".to_owned(),
        prs: vec!["https://github.com/demo/app/pull/2".to_owned()],
        ..CardNote::default()
    };
    let notes = &mut test_tools.cards.card_notes;
    notes.insert("DEMO-KB-002".to_owned(), in_review);
    notes.insert("DEMO-KB-007".to_owned(), CardNote::default());
    // DEMO-KB-003 is ready to start, and DEMO-KB-004 waits on it.
    let ready = ListedFacts {
        first_criterion: "The list shows ready cards".to_owned(),
        depends_on: Vec::new(),
    };
    let waiting = ListedFacts {
        depends_on: vec!["DEMO-KB-003".to_owned()],
        ..ready.clone()
    };
    let listed_facts = &mut test_tools.cards.listed_facts;
    listed_facts.insert("DEMO-KB-003".to_owned(), ready);
    listed_facts.insert("DEMO-KB-004".to_owned(), waiting);
    // DEMO-KB-007 is active, and its worker's merge request is pending.
    let worker = make_agent("demo-kb-007-impl", AgentStatus::Idle);
    let request = json!({
        "id": "aa0001",
        "version": 1,
        "state": "pending",
        "card": {"action": "merge", "target": "#20", "where": "demo/app"},
        "updated": Timestamp::now().to_string(),
        "pane_id": worker.pane_id,
    });
    let other_worker = make_agent("demo-kb-001-impl", AgentStatus::Idle);
    test_tools.herdr.agents.extend([worker, other_worker]);
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir(&requests).unwrap();
    fs::write(requests.join("aa0001.json"), request.to_string()).unwrap();
    save_pull_requests(&test_tools, &[(2, "FAILURE")]);
    test_tools
}

/// Saves the open pull requests of demo/app that the board reads, each
/// as its number and the conclusion of its one check, such as
/// `(2, "FAILURE")`.
fn save_pull_requests(test_tools: &TestTools, pull_requests: &[(u64, &str)]) {
    let rows: Vec<Value> = pull_requests
        .iter()
        .map(|(number, conclusion)| {
            json!({
                "number": number,
                "title": "Demo change",
                "repository": {"nameWithOwner": "demo/app"},
                "statusCheckRollup": [
                    {"__typename": "CheckRun", "status": "COMPLETED", "conclusion": conclusion}
                ],
            })
        })
        .collect();
    fs::create_dir_all(test_tools.pr_list.parent().unwrap()).unwrap();
    fs::write(
        &test_tools.pr_list,
        json!({"pullRequests": rows}).to_string(),
    )
    .unwrap();
}

/// Returns the key, readiness, step, detail and owner mark of each
/// card in `reply`, in the reply's order.
fn list_card_steps(reply: &Value) -> Value {
    let cards = reply["cards"].as_array().unwrap();
    let steps: Vec<Value> = cards
        .iter()
        .map(|card| {
            json!([
                card["key"],
                card["readiness"],
                card["next"],
                card["next_detail"],
                card["needs_owner"]
            ])
        })
        .collect();
    json!(steps)
}

/// A regent installed before this reply listed cards reads only the
/// fields the reply had then. A field that went missing or changed
/// its value would blank the phone's strip, so each must match the
/// reply saved from the hub before the change. `waiting_count` must
/// only be there, since it now counts waits where it counted rows.
#[test]
fn board_json_keeps_every_field_it_had() {
    let test_tools = make_tools_with_sample_board();
    let saved: Value =
        serde_json::from_str(include_str!("../../../samples/board-reply-before.json")).unwrap();

    let reply = print_json(&test_tools);

    for (field, value) in saved.as_object().unwrap() {
        if field == "waiting_count" {
            assert!(reply.get(field).is_some(), "{field}");
            continue;
        }
        assert_eq!(reply.get(field), Some(value), "{field}");
    }
}

/// Saves a waiting proposal that rewrites the draft card `card`.
fn save_refinement(test_tools: &TestTools, card: &str) {
    let proposal = Proposal {
        id: "0a1b".to_owned(),
        kind: ProposalKind::Refinement,
        state: ProposalState::Waiting,
        card: Some(card.parse().unwrap()),
        content_sha256: Some("ab12".to_owned()),
        title: "Watch the disks".to_owned(),
        context: "A full disk stops every upload.".to_owned(),
        acceptance_criteria: vec!["A full disk pages the user.".to_owned()],
        checks: Vec::new(),
        evidence: Vec::new(),
        goals_sha256: "cd34".to_owned(),
        project: "Demo".to_owned(),
        made_card: None,
        created_at: "2026-12-24T03:10:00Z".parse().unwrap(),
    };
    ProposalStore::new(test_tools.state_folder())
        .save(&proposal)
        .unwrap();
}

/// The sidebar count is `waiting_count`, so it must be the length of
/// `waits`, or the user counts more lines than the number says. The
/// sample board waits with one approval and one question, which fill
/// one row of the board's first group. The test adds one proposal,
/// which `proposals_count` must count too.
#[test]
fn board_json_counts_every_wait() {
    let test_tools = make_tools_with_sample_board();
    save_refinement(&test_tools, "DEMO-KB-005");

    let reply = print_json(&test_tools);

    let kinds: Vec<&str> = reply["waits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|wait| wait["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["approval", "question", "proposal"]);
    assert_eq!(reply["waiting_count"], 3);
    assert_eq!(reply["proposals_count"], 1);
}

/// A proposal in the store must reach page 6, where its draft lists
/// under REFINEMENTS. If the board read drops it, the page shows every
/// draft under DRAFT and the user never learns a rewrite waits.
#[test]
fn control_board_lists_proposal_draft_under_refinements() {
    let test_tools = make_tools_with_sample_board();
    save_refinement(&test_tools, "DEMO-KB-005");

    let (result, screens) = control(&test_tools, "press 6\n");

    result.unwrap();
    let lines: Vec<&str> = screens[1]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap())
        .collect();
    let heading = lines.iter().position(|line| *line == "v REFINEMENTS 1");
    let row = heading.map(|at| lines[at + 1]);
    assert_eq!(row, Some(" you  DEMO-KB-005"), "{lines:#?}");
}

/// The phone and the hub session act on each card's `next` word, so a
/// wrong word sends the user to a card that needs nothing, or hides
/// an approval that waits. The reply must give each sample card the
/// step its own facts lead to, with the user's steps marked.
#[test]
fn board_json_gives_each_card_its_step() {
    let test_tools = make_tools_with_sample_board();

    let reply = print_json(&test_tools);

    assert_eq!(
        list_card_steps(&reply),
        json!([
            ["DEMO-KB-001", "in_progress", "answer_question", "Q1", true],
            ["DEMO-KB-002", "in_review", "fix_ci", "PR #2 fails", false],
            [
                "DEMO-KB-007",
                "in_progress",
                "approve_request",
                "merge #20, demo/app",
                true
            ],
            ["DEMO-KB-003", "ready", "pick_up", null, false],
            [
                "DEMO-KB-004",
                "waiting_on",
                "wait_card",
                "waits on DEMO-KB-003",
                false
            ],
        ])
    );
    assert_eq!(reply["cards"][4]["waiting_on"], "DEMO-KB-003");
}

/// The phone's strip prints these counts beside the board's headings.
/// A count taken from the wrong stage tells the user that no card is
/// blocked when one is.
#[test]
fn board_json_counts_todo_blocked_draft_cards() {
    let test_tools = make_tools_with_sample_board();

    let reply = print_json(&test_tools);

    let counts = json!({
        "todo": reply["todo"],
        "blocked_count": reply["blocked_count"],
        "draft_count": reply["draft_count"],
    });
    assert_eq!(
        counts,
        json!({
            "todo": {"count": 2, "ready": 1, "queued": 0, "items": ["DEMO-KB-003", "DEMO-KB-004"]},
            "blocked_count": 1,
            "draft_count": 2,
        })
    );
}

/// The phone lists each request that waits for the user's yes, with
/// the session to open and the time it has left. A row with the wrong
/// session sends the user to a tab that asked for nothing.
#[test]
fn board_json_lists_pending_approvals() {
    let test_tools = make_tools_with_sample_board();

    let reply = print_json(&test_tools);

    let approvals = reply["pending_approvals"].as_array().unwrap();
    assert_eq!(approvals.len(), 1, "{reply}");
    let approval = &approvals[0];
    assert_eq!(
        json!([approval["ref"], approval["summary"], approval["session"]]),
        json!(["Aaa0001", "merge #20, demo/app", "demo-kb-007-impl"])
    );
    assert!(approval["time_left"].is_string(), "{approval}");
}

/// A board can hold hundreds of todo cards, and one `card show` for
/// each would take the read past the board's refresh time. The reply
/// must take a todo card's readiness and first criterion from the
/// card list alone, while it still reads the note of a card in review.
#[test]
fn board_json_reads_no_todo_card_note() {
    let test_tools = make_tools_with_sample_board();

    let reply = print_json(&test_tools);

    let reads = test_tools.cards.reads.borrow();
    let todo_keys = ["DEMO-KB-003", "DEMO-KB-004"];
    let has_read_todo = reads.iter().any(|key| todo_keys.contains(&key.as_str()));
    let has_read_in_review = reads.iter().any(|key| key == "DEMO-KB-002");
    assert!(!has_read_todo, "{reads:?}");
    assert!(has_read_in_review, "{reads:?}");
    assert_eq!(reply["problems"], json!([]));
    assert_eq!(
        reply["cards"][3]["work_summary"],
        "The list shows ready cards"
    );
}

/// `card list` is the slowest part of a read on a large board, and
/// the board refreshes every ten seconds. A second call would take
/// the reply past that, so one read must list the cards once, with a
/// hub running and with none.
#[test]
fn board_json_lists_cards_once() {
    let test_tools = make_tools_with_sample_board();
    let no_hub = Hubs::Live(test_tools.path().to_owned());

    print_json(&test_tools);
    let calls_with_hub = test_tools.cards.list_calls.replace(0);
    print_json_from(&test_tools, &no_hub, false);
    let calls_with_no_hub = test_tools.cards.list_calls.get();

    assert_eq!([calls_with_hub, calls_with_no_hub], [1, 1]);
}

/// With no hub running, the phone still shows the board. A card in
/// review must still read its failing check from its note and a todo
/// card its readiness, or the strip is wrong until a hub starts.
#[test]
fn board_json_gives_steps_with_no_hub() {
    let test_tools = make_tools_with_sample_board();
    let no_hub = Hubs::Live(test_tools.path().to_owned());

    let reply = print_json_from(&test_tools, &no_hub, false);

    let steps = list_card_steps(&reply);
    assert_eq!(
        json!([steps[1], steps[3]]),
        json!([
            ["DEMO-KB-002", "in_review", "fix_ci", "PR #2 fails", false],
            ["DEMO-KB-003", "ready", "pick_up", null, false],
        ])
    );
}

/// A request file that does not parse can be an approval that waits.
/// With no hub running the reply must still say so in `problems`, and
/// say it once, or the request goes missing without a word.
#[test]
fn board_json_hubless_reports_bad_request_file() {
    let test_tools = TestTools::new();
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir(&requests).unwrap();
    fs::write(requests.join("aa0001.json"), "{ cut short").unwrap();
    let no_hub = Hubs::Live(test_tools.path().to_owned());

    let reply = print_json_from(&test_tools, &no_hub, false);

    let problems = reply["problems"].as_array().unwrap();
    let about_requests: Vec<&str> = problems
        .iter()
        .filter_map(Value::as_str)
        .filter(|line| line.starts_with("requests:"))
        .collect();
    assert_eq!(
        about_requests,
        ["requests: 1 files did not parse"],
        "{reply}"
    );
}

/// A worker that stops to ask in its own tab moves nothing until the
/// user opens that tab. The reply must hand its card to the user with
/// the session's name, or the phone shows the card as at work.
#[test]
fn board_json_gives_blocked_worker_to_owner() {
    let mut test_tools = TestTools::new();
    add_card_with_questions(&mut test_tools, "DEMO-KB-001", Vec::new());
    let blocked = make_agent("demo-kb-001-impl", AgentStatus::Blocked);
    test_tools.herdr.agents.push(blocked);

    let reply = print_json(&test_tools);

    assert_eq!(
        list_card_steps(&reply),
        json!([[
            "DEMO-KB-001",
            "in_progress",
            "check_stalled",
            "demo-kb-001-impl blocked",
            true
        ]])
    );
}

/// A worker can still be at work on a card in review, as when it
/// fixes what a review found. The reply must say the card waits on
/// its worker, or the user is sent to review a pull request that is
/// about to change.
#[test]
fn board_json_in_review_waits_on_worker() {
    let mut test_tools = TestTools::new();
    let key = "DEMO-KB-001";
    test_tools
        .cards
        .stages
        .insert(key.to_owned(), Stage::InReview);
    let note = CardNote {
        prs: vec!["https://github.com/demo/app/pull/2".to_owned()],
        ..CardNote::default()
    };
    test_tools.cards.card_notes.insert(key.to_owned(), note);
    save_pull_requests(&test_tools, &[(2, "SUCCESS")]);
    let worker = make_agent("demo-kb-001-impl", AgentStatus::Working);
    test_tools.herdr.agents.push(worker);

    let reply = print_json(&test_tools);

    assert_eq!(
        list_card_steps(&reply),
        json!([["DEMO-KB-001", "in_review", "wait_worker", null, false]])
    );
}

/// `card show` can fail for one card, as on a network drive that
/// drops a read. The reply must hand that card to the user, keep the
/// step of every other card and say once in `problems` that `card`
/// failed, or one bad note blanks the board.
#[test]
fn board_json_gives_unreadable_card_to_owner() {
    let mut test_tools = TestTools::new();
    add_card_with_questions(&mut test_tools, "DEMO-KB-001", Vec::new());
    // No note in the fake, so its `card show` fails.
    let unreadable = "DEMO-KB-002".to_owned();
    test_tools.cards.stages.insert(unreadable, Stage::Active);

    let reply = print_json(&test_tools);

    assert_eq!(
        list_card_steps(&reply),
        json!([
            ["DEMO-KB-001", "in_progress", "start_worker", null, false],
            [
                "DEMO-KB-002",
                "in_progress",
                "check_stalled",
                "card unreadable",
                true
            ],
        ])
    );
    let problems = reply["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{reply}");
    assert!(problems[0].as_str().unwrap().starts_with("cards: "));
}

/// A card can link two open pull requests, as when a fix follows the
/// first. The reply must send the worker to a failing one, whichever
/// link is newer, and name the newest when both pass, or a red check
/// hides behind a green one.
#[test]
fn board_json_reads_failing_linked_pr_first() {
    let mut test_tools = TestTools::new();
    let key = "DEMO-KB-001";
    test_tools
        .cards
        .stages
        .insert(key.to_owned(), Stage::InReview);
    let note = CardNote {
        prs: vec![
            "https://github.com/demo/app/pull/10".to_owned(),
            "https://github.com/demo/app/pull/11".to_owned(),
        ],
        ..CardNote::default()
    };
    test_tools.cards.card_notes.insert(key.to_owned(), note);

    save_pull_requests(&test_tools, &[(10, "FAILURE"), (11, "SUCCESS")]);
    let older_fails = print_json(&test_tools);
    save_pull_requests(&test_tools, &[(10, "SUCCESS"), (11, "SUCCESS")]);
    let both_pass = print_json(&test_tools);

    let read_step =
        |reply: &Value| json!([reply["cards"][0]["next"], reply["cards"][0]["next_detail"]]);
    assert_eq!(read_step(&older_fails), json!(["fix_ci", "PR #10 fails"]));
    assert_eq!(read_step(&both_pass), json!(["review_pr", "PR #11"]));
}

/// A dropped card never gets done, so a card that depends on one
/// would wait for good and no one would hear of it. The reply must
/// hand that card to the user, and must offer a card whose dependency
/// is done, or the pickup queue never starts it.
#[test]
fn board_json_reads_done_and_dropped_dependencies() {
    let mut test_tools = TestTools::new();
    let stages = &mut test_tools.cards.stages;
    stages.insert("DEMO-KB-001".to_owned(), Stage::Dropped);
    stages.insert("DEMO-KB-002".to_owned(), Stage::Todo);
    stages.insert("DEMO-KB-003".to_owned(), Stage::Done);
    stages.insert("DEMO-KB-004".to_owned(), Stage::Todo);
    let depends_on_dropped = ListedFacts {
        first_criterion: "The list shows ready cards".to_owned(),
        depends_on: vec!["DEMO-KB-001".to_owned()],
    };
    let depends_on_done = ListedFacts {
        depends_on: vec!["DEMO-KB-003".to_owned()],
        ..depends_on_dropped.clone()
    };
    let listed_facts = &mut test_tools.cards.listed_facts;
    listed_facts.insert("DEMO-KB-002".to_owned(), depends_on_dropped);
    listed_facts.insert("DEMO-KB-004".to_owned(), depends_on_done);

    let reply = print_json(&test_tools);

    assert_eq!(
        list_card_steps(&reply),
        json!([
            ["DEMO-KB-004", "ready", "pick_up", null, false],
            [
                "DEMO-KB-002",
                "waiting_on",
                "check_stalled",
                "depends on dropped card DEMO-KB-001",
                true
            ],
        ])
    );
    assert_eq!(reply["cards"][1]["waiting_on"], "DEMO-KB-001");
    assert_eq!(reply["todo"]["ready"], 1);
}

/// Returns doubles with todo cards DEMO-KB-001 to DEMO-KB-025, none
/// of them ready to start.
fn make_tools_with_many_todo_cards() -> TestTools {
    let mut test_tools = TestTools::new();
    for number in 1..=25 {
        let key = format!("DEMO-KB-{number:03}");
        test_tools.cards.stages.insert(key, Stage::Todo);
    }
    test_tools
}

/// The phone's strip needs only the first todo cards, while a caller
/// that wants the whole list asks for it. The reply must stop at 20
/// cards and still count every one, and list all of them when asked.
#[test]
fn board_json_lists_every_todo_with_flag() {
    let test_tools = make_tools_with_many_todo_cards();
    let hubs = Hubs::Given(test_tools.run_path());

    let first = print_json_from(&test_tools, &hubs, false);
    let every = print_json_from(&test_tools, &hubs, true);

    let count_listed = |reply: &Value| {
        let items = reply["todo"]["items"].as_array().unwrap().len();
        let cards = reply["cards"].as_array().unwrap().len();
        json!([reply["todo"]["count"], items, cards])
    };
    assert_eq!(count_listed(&first), json!([25, 20, 20]));
    assert_eq!(count_listed(&every), json!([25, 25, 25]));
}

/// The reply lists only 20 of a board's todo cards, and the phone
/// offers those to start. A ready card must come before every card
/// that cannot start yet, or the one card to pick up falls past the
/// cut.
#[test]
fn board_json_lists_ready_todo_cards_first() {
    let mut test_tools = make_tools_with_many_todo_cards();
    let ready = ListedFacts {
        first_criterion: "The list shows ready cards".to_owned(),
        depends_on: Vec::new(),
    };
    let listed_facts = &mut test_tools.cards.listed_facts;
    listed_facts.insert("DEMO-KB-025".to_owned(), ready);

    let reply = print_json(&test_tools);

    assert_eq!(reply["todo"]["items"][0], "DEMO-KB-025");
    assert_eq!(reply["todo"]["items"][1], "DEMO-KB-001");
}

/// A card of a stalled auto run has no worker to wait for, so nothing
/// moves until the user looks. The reply must hand that card to the
/// user with the run's reason, or the phone shows it as at work.
#[test]
fn board_json_gives_stalled_run_to_owner() {
    let mut test_tools = TestTools::new();
    let run = test_tools.path().join("herdr-hub.auto");
    fs::create_dir(&run).unwrap();
    let started = r#"{"at":"2026-11-12T08:00:00Z","event":"watch_started","hub":"auto-hub-3"}"#;
    fs::write(run.join("events.jsonl"), format!("{started}\n")).unwrap();
    let approved = Timestamp::now()
        .checked_sub(SignedDuration::from_mins(60))
        .unwrap()
        .to_zoned(TimeZone::UTC);
    let approved_text = format!(
        "# Auto run 3 approved\n\nApproved: {}\n\n# Auto run 3\n\n## Run\n\
         - DEMO-KB-001 demo: retry\n",
        approved.strftime("%Y-%m-%d %H:%M")
    );
    fs::write(run.join("approved.md"), approved_text).unwrap();
    test_tools
        .herdr
        .agents
        .push(make_agent("auto-hub-3", AgentStatus::Idle));
    add_card_with_questions(&mut test_tools, "DEMO-KB-001", Vec::new());
    let hubs = Hubs::Live(test_tools.path().to_owned());

    let reply = print_json_from(&test_tools, &hubs, false);

    let card = &reply["cards"][0];
    assert_eq!(
        json!([card["next"], card["next_detail"], card["needs_owner"]]),
        json!(["check_stalled", "auto run stalled, not started", true])
    );
}
