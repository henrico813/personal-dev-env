mod common;

use std::fs::{self, File};
use std::io::Write;
use std::time::{Duration, SystemTime};

use hub::board::{self, Hubs, ScreenSize};
use hub::external::cards::{CardBoardCounts, CardNote, OpenItem, Stage};
use hub::external::herdr::{Agent, AgentStatus};
use hub::shared::HubError;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use common::{TestTools, make_agent};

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
    test_tools
}

/// An agent checks the board by tapping what the user taps. Each step
/// must print the screen it leads to, or the agent reports a screen the
/// user never sees.
#[test]
fn control_board_prints_screen_after_each_step() {
    let test_tools = make_tools_with_todo_card();

    let steps = "tap block:active\ntap card:DEMO-KB-007\npress q\npress q\npress q\n";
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
        ("tap block:active", "list"),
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

    let steps = "tap block:active\ntap card:DEMO-KB-007\n";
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
    let outcome = board::print_board_json(
        &test_tools.tools(),
        &Hubs::Given(test_tools.run_path()),
        &TimeZone::UTC,
    )
    .unwrap();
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
        "waiting_count": reply["waiting_count"],
        "active": reply["active"],
        "in_review": reply["in_review"],
    });
    assert_eq!(
        counts,
        json!({
            "waiting_count": 3,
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
