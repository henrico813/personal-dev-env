//! Tests of `hub waiting`.

use std::fs;
use std::path::Path;

use hub::decisions::asking::run_ask_session;
use hub::decisions::waiting_list::{run_set_count, run_waiting, run_waiting_json};
use hub::external::cards::{CardNote, OpenItem, Stage};
use hub::external::herdr::{Agent, AgentStatus, HerdrError};
use hub::layout::needs_you::run_flag;
use hub::shared::AgentName;
use hub::shared::proposals::{Proposal, ProposalKind, ProposalState, ProposalStore};
use jiff::Timestamp;
use jiff::civil::date;
use serde_json::{Value, json};

use crate::commands::{make_invocation, run_hub};
use crate::common::{
    InMemoryCards, InMemoryHerdr, ListedFacts, QUESTION, TestTools, commit_file, make_agent,
    make_card_repo, make_time, make_time_1830, read_saved_waits, run_hub_next,
};
use crate::watch::{WORKER, add_worker, make_watched_run};

/// `--json` prints the wait list as one JSON line for a program to
/// read, and `--set-count` only labels the sidebar row, as regent
/// asks after each board read. Read as the plain list, either prints
/// lines its caller cannot use.
#[test]
fn waiting_flags_replace_the_plain_list() {
    let cases = [
        (
            "json",
            vec!["waiting", "--json"],
            vec![r#"{"waiting_count":0,"waits":[]}"#],
        ),
        ("set-count", vec!["waiting", "--set-count", "3"], vec![]),
    ];

    for (case_name, args, expected) in cases {
        let test_tools = TestTools::new();

        let lines = run_hub(&make_invocation(&test_tools), &args).unwrap();

        assert_eq!(lines, expected, "{case_name}");
    }
}

/// Adds the idle session `docs-fix` and saves `QUESTION` as
/// its session question, asked at 18:30 on 2026-12-14.
fn ask_session_question(test_tools: &mut TestTools) {
    let agent = make_agent("docs-fix", AgentStatus::Idle);
    test_tools.herdr.agents.push(agent);
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap();
}

/// Adds the idle session `docs-fix` and flags it with the reason
/// `needs the API key`, as a session whose run folder is `run`.
fn set_session_flag(test_tools: &mut TestTools, run: Option<&Path>) {
    let agent = make_agent("docs-fix", AgentStatus::Idle);
    test_tools.herdr.agents.push(agent);
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_flag(
        &test_tools.tools(),
        Some(&name),
        "needs the API key",
        true,
        run,
        &now,
    )
    .unwrap();
}

/// Puts card `key` in `stage` with one Open Questions item, Q1, titled
/// `title` with two choices, asked on `day` of November 2026 or
/// undated.
fn add_question_card(
    cards: &mut InMemoryCards,
    key: &str,
    stage: Stage,
    title: &str,
    day: Option<i8>,
) {
    cards.stages.insert(key.to_owned(), stage);
    let item = OpenItem {
        number: 1,
        asked: day.map(|day| date(2026, 11, day)),
        text: title.to_owned(),
        lines: vec!["- A. Yes.".to_owned(), "- B. No.".to_owned()],
    };
    let note = CardNote {
        project: "Demo".to_owned(),
        open_questions: vec![item],
        ..CardNote::default()
    };
    cards.card_notes.insert(key.to_owned(), note);
}

/// The user answers from the end of the hub's newest message, so
/// every open question must show there whole, with its label and the
/// key that answers it. The oldest comes first even when its card key
/// sorts later, since it has waited longest, and an undated item typed
/// by hand comes last. A card's second question takes its own place
/// and number, so it never hides behind the first.
#[test]
fn run_waiting_prints_every_question_oldest_first() {
    let mut test_tools = TestTools::new();
    let cards = &mut test_tools.cards;
    add_question_card(
        cards,
        "DEMO-KB-001",
        Stage::Active,
        "Drop the old page",
        None,
    );
    add_question_card(cards, "DEMO-KB-002", Stage::Active, "Pick a name", Some(24));
    add_question_card(
        cards,
        "DEMO-KB-009",
        Stage::Todo,
        "Deploy tonight",
        Some(21),
    );
    let second = OpenItem {
        number: 5,
        asked: Some(date(2026, 11, 25)),
        text: "Keep the old logs".to_owned(),
        lines: Vec::new(),
    };
    let note = cards.card_notes.get_mut("DEMO-KB-009").unwrap();
    note.open_questions.push(second);

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "4 wait on you: 4 questions.",
            "",
            "**Q1. Deploy tonight (DEMO-KB-009, asked 2026-11-21)**",
            "- A. Yes.",
            "- B. No.",
            "",
            "**Q2. Pick a name (DEMO-KB-002, asked 2026-11-24)**",
            "- A. Yes.",
            "- B. No.",
            "",
            "**Q3. Keep the old logs (DEMO-KB-009, asked 2026-11-25)**",
            "",
            "**Q4. Drop the old page (DEMO-KB-001, undated)**",
            "- A. Yes.",
            "- B. No.",
            "",
            "Reply like `Q1A`.",
        ]
    );
}

/// Only questions on todo, active, in-review and blocked cards wait on
/// the user. Draft cards are the user's backlog, and done or dropped
/// cards need no answer, so listing them buries the questions that do.
#[test]
fn run_waiting_skips_draft_done_dropped_cards() {
    let mut test_tools = TestTools::new();
    let cards = &mut test_tools.cards;
    let stages = [
        ("DEMO-KB-001", Stage::Draft),
        ("DEMO-KB-002", Stage::Todo),
        ("DEMO-KB-003", Stage::Active),
        ("DEMO-KB-004", Stage::InReview),
        ("DEMO-KB-005", Stage::Blocked),
        ("DEMO-KB-006", Stage::Done),
        ("DEMO-KB-007", Stage::Dropped),
    ];
    for (key, stage) in stages {
        add_question_card(cards, key, stage, "Deploy tonight", Some(21));
    }

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    let titles: Vec<&str> = outcome
        .lines
        .iter()
        .filter(|line| line.starts_with("**Q"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        titles,
        [
            "**Q1. Deploy tonight (DEMO-KB-002, asked 2026-11-21)**",
            "**Q2. Deploy tonight (DEMO-KB-003, asked 2026-11-21)**",
            "**Q3. Deploy tonight (DEMO-KB-004, asked 2026-11-21)**",
            "**Q4. Deploy tonight (DEMO-KB-005, asked 2026-11-21)**",
        ]
    );
}

/// The user glances at the sidebar to see whether anything waits, so
/// the hub's row carries the count of every wait, card and session
/// questions among them, and a worker's row does not. Once questions
/// are answered, the row must drop its old count.
#[test]
fn run_waiting_shows_count_on_hub_row() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-7", AgentStatus::Idle),
        make_agent("demo-impl", AgentStatus::Working),
    ];
    let cards = &mut test_tools.cards;
    add_question_card(
        cards,
        "DEMO-KB-001",
        Stage::Active,
        "Deploy tonight",
        Some(21),
    );
    add_question_card(cards, "DEMO-KB-002", Stage::Active, "Pick a name", Some(22));
    ask_session_question(&mut test_tools);

    run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();
    // Both cards go too, since a card whose note is gone is itself a wait.
    test_tools.cards.card_notes.clear();
    test_tools.cards.stages.clear();
    run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        *test_tools.herdr.waiting_counts.borrow(),
        [
            ("w1:kanban-hub-7".to_owned(), 3),
            ("w1:kanban-hub-7".to_owned(), 1),
        ]
    );
}

/// regent's board timer keeps the hub row's count right when the hub
/// agent skips `hub waiting`. It must set the count it is given and
/// print nothing, or the timer would spam the hub's screen.
#[test]
fn run_set_count_shows_count_on_hub_row() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-7", AgentStatus::Idle),
        make_agent("demo-impl", AgentStatus::Working),
    ];

    let outcome = run_set_count(&test_tools.tools(), 3).unwrap();

    assert!(outcome.lines.is_empty());
    assert_eq!(
        *test_tools.herdr.waiting_counts.borrow(),
        [("w1:kanban-hub-7".to_owned(), 3)]
    );
}

/// regent's timer sets the count after each board read. While the user
/// is away it must keep the word `away` on the row, or the row would
/// lose it at the next board read.
#[test]
fn run_set_count_keeps_away_word() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("kanban-hub-7", AgentStatus::Idle)];
    test_tools.save_away_sample("away.json");

    run_set_count(&test_tools.tools(), 3).unwrap();

    assert_eq!(*test_tools.herdr.away_panes.borrow(), ["w1:kanban-hub-7"]);
}

/// The user may run a second hub beside the main one, each in its own
/// run. The count must stay on the top hub row, the older run's hub,
/// even after the newer hub runs `hub next` last, so it never jumps
/// between rows or shows twice.
#[test]
fn run_waiting_counts_on_older_runs_hub() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        Agent {
            session_id: Some("ses_main".to_owned()),
            ..make_agent("kanban-hub-7", AgentStatus::Working)
        },
        Agent {
            session_id: Some("ses_side".to_owned()),
            ..make_agent("side-hub-3", AgentStatus::Idle)
        },
    ];
    run_hub_next(&mut test_tools, "main", "ses_main");
    run_hub_next(&mut test_tools, "side", "ses_side");
    add_question_card(
        &mut test_tools.cards,
        "DEMO-KB-001",
        Stage::Active,
        "Deploy tonight",
        Some(21),
    );

    run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        *test_tools.herdr.waiting_counts.borrow(),
        [("w1:kanban-hub-7".to_owned(), 1)]
    );
}

/// Returns the bold title lines of `hub waiting`'s output.
fn find_title_lines(lines: &[String]) -> Vec<&str> {
    lines
        .iter()
        .filter(|line| line.starts_with("**Q"))
        .map(String::as_str)
        .collect()
}

/// Returns the `tab` lines of `hub waiting`'s output.
fn find_tab_lines(lines: &[String]) -> Vec<&str> {
    lines
        .iter()
        .filter(|line| line.starts_with("tab "))
        .map(String::as_str)
        .collect()
}

/// The user may reply to an older message, so an answered question's
/// number must not go to a new question while others in its batch
/// still wait. Once none waits, numbering starts again at Q1, so keys
/// stay one digit.
#[test]
fn run_waiting_keeps_numbers_until_batch_ends() {
    let mut test_tools = TestTools::new();
    let cards = &mut test_tools.cards;
    add_question_card(cards, "DEMO-KB-001", Stage::Active, "Deploy", Some(21));
    add_question_card(cards, "DEMO-KB-002", Stage::Active, "Name", Some(22));
    run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    let cards = &mut test_tools.cards;
    cards.card_notes.remove("DEMO-KB-002");
    add_question_card(cards, "DEMO-KB-003", Stage::Active, "Logs", Some(23));
    let mid_batch = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();
    let cards = &mut test_tools.cards;
    cards.card_notes.clear();
    add_question_card(cards, "DEMO-KB-004", Stage::Active, "Rename", Some(24));
    let next_batch = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        find_title_lines(&mid_batch.lines),
        [
            "**Q1. Deploy (DEMO-KB-001, asked 2026-11-21)**",
            "**Q3. Logs (DEMO-KB-003, asked 2026-11-23)**",
        ]
    );
    assert_eq!(
        find_title_lines(&next_batch.lines),
        ["**Q1. Rename (DEMO-KB-004, asked 2026-11-24)**"]
    );
}

/// A reply key has one digit, so at most nine questions show. The
/// count and the Held line tell the user that more wait, so none is
/// forgotten.
#[test]
fn run_waiting_holds_questions_past_q9() {
    let mut test_tools = TestTools::new();
    let cards = &mut test_tools.cards;
    for day in 1..=10 {
        let key = format!("DEMO-KB-{day:03}");
        add_question_card(cards, &key, Stage::Active, "Pick", Some(day));
    }

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(outcome.lines[0], "10 wait on you: 10 questions.");
    assert_eq!(
        outcome.lines[outcome.lines.len() - 2],
        "Held: 1 question, shown once Q1 to Q9 are answered."
    );
}

/// The user reads one count and acts on each line under it. A wait
/// of any kind left out of the first line or the sidebar count hides
/// there, and a line printed twice makes the count look wrong.
#[test]
fn run_waiting_counts_every_wait_kind() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-7", AgentStatus::Idle),
        make_agent("build-fix", AgentStatus::Blocked),
    ];
    set_session_flag(&mut test_tools, None);
    let cards = &mut test_tools.cards;
    add_question_card(cards, "DEMO-KB-001", Stage::Active, "Deploy", Some(21));
    let three_hours_later = make_time("2026-12-14T21:30:00+00:00[+00:00]");

    let outcome = run_waiting(&test_tools.tools(), &three_hours_later).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "3 wait on you: 1 question, 2 tabs.",
            "",
            "**Q1. Deploy (DEMO-KB-001, asked 2026-11-21)**",
            "- A. Yes.",
            "- B. No.",
            "tab docs-fix: needs the API key (go docs-fix, 3h)",
            "tab build-fix: blocked, waits for you in its tab (go build-fix)",
            "",
            "Reply like `Q1A`.",
        ]
    );
    assert_eq!(
        *test_tools.herdr.waiting_counts.borrow(),
        [("w1:kanban-hub-7".to_owned(), 3)]
    );
}

/// A "needs you" mark alone is no wait, since nothing saved says
/// what the session waits on. A line for it would give the user a
/// tab to open and no cause.
#[test]
fn run_waiting_skips_mark_without_wait() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![Agent {
        marked: true,
        ..make_agent("docs-fix", AgentStatus::Idle)
    }];

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(outcome.lines, ["Nothing waits on you."]);
}

/// A blocked pane asks its question on its own screen. Its newest
/// line tells the user what it asks before they open the tab, where
/// the fixed words alone would say only that it waits.
#[test]
fn run_waiting_prints_blocked_panes_newest_line() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("build-fix", AgentStatus::Blocked)];
    let screen = "Edit config.toml\n  Allow this edit? (y/n)  \n\n";
    test_tools
        .herdr
        .screens
        .insert("build-fix".to_owned(), screen.to_owned());

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        find_tab_lines(&outcome.lines),
        ["tab build-fix: Allow this edit? (y/n) (go build-fix)"]
    );
}

/// The run folder of the hub `auto-hub-3` in the runs folder, with
/// that hub's session in Herdr and no watcher running.
fn add_hub_without_watcher(test_tools: &mut TestTools) {
    let run = test_tools.path().join("herdr-hub.auto");
    fs::create_dir(&run).unwrap();
    let started = r#"{"at":"2026-11-12T08:00:00Z","event":"watch_started","hub":"auto-hub-3"}"#;
    fs::write(run.join("events.jsonl"), format!("{started}\n")).unwrap();
    let hub = make_agent("auto-hub-3", AgentStatus::Idle);
    test_tools.herdr.agents.push(hub);
}

/// With no watcher, no report reaches the user, and only this line
/// says so. It must lead the list and name the command that starts
/// the watcher, or the user reads a calm list while nothing is watched.
#[test]
fn run_waiting_prints_stopped_watcher_fault() {
    let mut test_tools = TestTools::new();
    add_hub_without_watcher(&mut test_tools);

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "1 wait on you: 1 fault.",
            "!   hub watcher stopped (hub watch start)",
        ]
    );
}

/// A request that waits for the user's yes expires when it is not
/// seen. Its line must give the reference, the pull request and the
/// time left, then `/q`, the command that shows it.
#[test]
fn run_waiting_prints_pending_approval_line() {
    let mut test_tools = TestTools::new();
    let worker = make_agent("demo-impl", AgentStatus::Idle);
    let request = json!({
        "id": "aa0001",
        "version": 1,
        "state": "pending",
        "card": {"action": "merge", "target": "#20", "where": "demo/app"},
        "updated": Timestamp::now().to_string(),
        "pane_id": worker.pane_id,
    });
    test_tools.herdr.agents.push(worker);
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir(&requests).unwrap();
    fs::write(requests.join("aa0001.json"), request.to_string()).unwrap();

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(outcome.lines[0], "1 wait on you: 1 approval.");
    // The time left counts down from the real clock, so it is not compared.
    let line = &outcome.lines[1];
    let names_the_request = line.starts_with("apv Aaa0001 merge #20, demo/app (");
    let ends_with_command = line.ends_with(" left) /q");
    assert!(names_the_request && ends_with_command, "{line}");
    assert_eq!(outcome.lines.len(), 2);
}

/// A card that depends on a dropped card never starts until the user
/// looks, and no session asks about it. Its line must give the card,
/// its title and the reason, or the card waits for good unseen.
#[test]
fn run_waiting_prints_card_wait_line() {
    let mut test_tools = TestTools::new();
    let cards = &mut test_tools.cards;
    cards
        .stages
        .insert("DEMO-KB-001".to_owned(), Stage::Dropped);
    cards.stages.insert("DEMO-KB-002".to_owned(), Stage::Todo);
    let note = CardNote {
        title: "Retry failed uploads".to_owned(),
        ..CardNote::default()
    };
    cards.card_notes.insert("DEMO-KB-002".to_owned(), note);
    let depends_on_dropped = ListedFacts {
        first_criterion: "A failed upload retries".to_owned(),
        depends_on: vec!["DEMO-KB-001".to_owned()],
    };
    cards
        .listed_facts
        .insert("DEMO-KB-002".to_owned(), depends_on_dropped);

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "1 wait on you: 1 card.",
            "card DEMO-KB-002: Retry failed uploads (depends on dropped card DEMO-KB-001)",
        ]
    );
}

/// A binary file changed on both sides is a conflict no rebase can
/// settle, so no hub is woken for it. The card must show in the wait
/// list with the conflict, or nobody learns its branch cannot merge.
#[test]
fn run_waiting_prints_structural_conflict_card() {
    let mut test_tools = TestTools::new();
    let run = make_watched_run(&mut test_tools);
    add_worker(run.path(), WORKER);
    // The card's branch and its base each commit another binary file
    // under one name.
    let main = make_card_repo(&test_tools.path().join("repo"));
    let worktree = test_tools.path().join("repo/card-wt");
    commit_file(&main, "image.bin", "\0base");
    commit_file(&worktree, "image.bin", "\0card");
    let worker = Agent {
        folders: vec![worktree],
        ..make_agent(WORKER, AgentStatus::Working)
    };
    test_tools.herdr.agents.push(worker);
    let cards = &mut test_tools.cards;
    cards.stages.insert("DEMO-KB-007".to_owned(), Stage::Active);
    let note = CardNote {
        title: "Retry failed uploads".to_owned(),
        ..CardNote::default()
    };
    cards.card_notes.insert("DEMO-KB-007".to_owned(), note);

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    // The hub's own session can add lines, so only the card's is read.
    let card_line = "card DEMO-KB-007: Retry failed uploads (conflict (1 file), binary)";
    let lists_the_card = outcome.lines.iter().any(|line| line == card_line);
    assert!(lists_the_card, "{:?}", outcome.lines);
}

/// A pull request whose checks pass waits only for the user's review.
/// Its line must name the card and the pull request, or the card sits
/// in review with nothing that tells the user it is their turn.
#[test]
fn run_waiting_prints_review_line() {
    let mut test_tools = TestTools::new();
    let cards = &mut test_tools.cards;
    cards
        .stages
        .insert("DEMO-KB-002".to_owned(), Stage::InReview);
    let note = CardNote {
        title: "Retry failed uploads".to_owned(),
        prs: vec!["https://github.com/demo/app/pull/2".to_owned()],
        ..CardNote::default()
    };
    cards.card_notes.insert("DEMO-KB-002".to_owned(), note);
    // The open pull requests the board reads, with one passing check on #2.
    let pull_requests = json!({"pullRequests": [{
        "number": 2,
        "title": "Demo change",
        "repository": {"nameWithOwner": "demo/app"},
        "statusCheckRollup": [
            {"__typename": "CheckRun", "status": "COMPLETED", "conclusion": "SUCCESS"}
        ],
    }]});
    fs::create_dir_all(test_tools.pr_list.parent().unwrap()).unwrap();
    fs::write(&test_tools.pr_list, pull_requests.to_string()).unwrap();

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines,
        ["1 wait on you: 1 review.", "rev DEMO-KB-002 review PR #2"]
    );
}

/// A wait the user has left for more than a day is the one most
/// likely forgotten. Its line must start with `! ` and give its age
/// in days, or it looks like one asked this morning.
#[test]
fn run_waiting_marks_wait_older_than_day() {
    let mut test_tools = TestTools::new();
    set_session_flag(&mut test_tools, None);
    let two_days_later = make_time("2026-12-16T19:00:00+00:00[+00:00]");

    let outcome = run_waiting(&test_tools.tools(), &two_days_later).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "1 wait on you: 1 tab.",
            "! tab docs-fix: needs the API key (go docs-fix, 2d)",
        ]
    );
}

/// A program reads `hub waiting --json` in place of the printed list.
/// Its count must be the length of its list, and a question must
/// carry the Q number the printed list gives it, or a caller counts
/// or answers something else than the user sees.
#[test]
fn run_waiting_json_prints_the_wait_list() {
    let mut test_tools = TestTools::new();
    set_session_flag(&mut test_tools, None);
    let cards = &mut test_tools.cards;
    add_question_card(cards, "DEMO-KB-001", Stage::Active, "Deploy", Some(21));

    let outcome = run_waiting_json(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(outcome.lines.len(), 1);
    let reply: Value = serde_json::from_str(&outcome.lines[0]).unwrap();
    assert_eq!(reply["waiting_count"], 2);
    assert_eq!(
        reply["waits"],
        json!([
            {
                "id": "DEMO-KB-001:1",
                "kind": "question",
                "number": 1,
                "text": "Deploy",
                "card": "DEMO-KB-001",
                "session": null,
                "asked_at": "2026-11-21T00:00:00Z",
                "answer_with": "/q",
            },
            {
                "id": "flag:docs-fix",
                "kind": "tab",
                "number": null,
                "text": "needs the API key",
                "card": null,
                "session": "docs-fix",
                "asked_at": "2026-12-14T18:30:00Z",
                "answer_with": "go docs-fix",
            },
        ])
    );
}

/// A pick goes on without the user, so `hub waiting` only counts it.
/// A held pick waits, so it stays in the user's sight, with its `Pick:`
/// and `Held:` lines worded as one line.
#[test]
fn run_waiting_counts_picks_lists_held_pick() {
    let mut test_tools = TestTools::new();
    let cards = &mut test_tools.cards;
    add_question_card(
        cards,
        "DEMO-KB-007",
        Stage::Active,
        "Name the flag",
        Some(24),
    );
    add_question_card(
        cards,
        "DEMO-KB-008",
        Stage::Active,
        "Drop the old page",
        Some(25),
    );
    let pick = &mut cards
        .card_notes
        .get_mut("DEMO-KB-007")
        .unwrap()
        .open_questions[0];
    pick.lines.insert(0, "Pick: A".to_owned());
    let held = &mut cards
        .card_notes
        .get_mut("DEMO-KB-008")
        .unwrap()
        .open_questions[0];
    held.lines
        .splice(0..0, ["Held: data-shape".to_owned(), "Pick: A".to_owned()]);

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "1 wait on you: 1 question.",
            "",
            "**Q1. Drop the old page (DEMO-KB-008, asked 2026-11-25)**",
            "Went ahead on A. Waits for you: data-shape.",
            "- A. Yes.",
            "- B. No.",
            "",
            "Reply like `Q1A`.",
            "1 pick went ahead without you.",
        ]
    );
}

/// A question asked with `hub ask --wait` has a `Held:` line and no
/// `Pick:` line. The user must read why it waited for them, in the
/// same words a held pick uses, and never as a bare `Held: merge`,
/// which looks like the line that counts the questions past Q9.
#[test]
fn run_waiting_words_held_question_reason() {
    let mut test_tools = TestTools::new();
    let cards = &mut test_tools.cards;
    add_question_card(
        cards,
        "DEMO-KB-007",
        Stage::Active,
        "Merge the fix",
        Some(24),
    );
    let held = &mut cards
        .card_notes
        .get_mut("DEMO-KB-007")
        .unwrap()
        .open_questions[0];
    held.lines.insert(0, "Held: merge".to_owned());

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "1 wait on you: 1 question.",
            "",
            "**Q1. Merge the fix (DEMO-KB-007, asked 2026-11-24)**",
            "Waits for you: merge.",
            "- A. Yes.",
            "- B. No.",
            "",
            "Reply like `Q1A`.",
        ]
    );
}

/// The hub ends every message to the user with this output, so its
/// `You are away` line and the hub's row are where the user sees that they are
/// still away, and the line says how to end it.
#[test]
fn run_waiting_says_away_and_labels_row() {
    let cases = [
        (
            "away.json",
            vec![
                "Nothing waits on you.",
                "You are away since 17:51. Say \"back\" when you are back.",
            ],
            vec!["w1:kanban-hub-7"],
        ),
        ("away-here.json", vec!["Nothing waits on you."], vec![]),
    ];

    for (sample, expected_lines, expected_away_panes) in cases {
        let mut test_tools = TestTools::new();
        test_tools.herdr.agents = vec![make_agent("kanban-hub-7", AgentStatus::Idle)];
        test_tools.save_away_sample(sample);

        let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

        assert_eq!(outcome.lines, expected_lines, "{sample}");
        assert_eq!(
            *test_tools.herdr.away_panes.borrow(),
            expected_away_panes,
            "{sample}"
        );
    }
}

/// A reply key such as `Q2A` must name one question. A session
/// question numbered from Q1 beside the card questions would share a
/// key with one of them, and the answer could land on either.
#[test]
fn run_waiting_numbers_both_question_kinds() {
    let mut test_tools = TestTools::new();
    let cards = &mut test_tools.cards;
    add_question_card(cards, "DEMO-KB-001", Stage::Active, "Pick a name", Some(21));
    ask_session_question(&mut test_tools);

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "2 wait on you: 2 questions.",
            "",
            "**Q1. Pick a name (DEMO-KB-001, asked 2026-11-21)**",
            "- A. Yes.",
            "- B. No.",
            "",
            "**Q2. Deploy tonight? (docs-fix, asked 2026-12-14)**",
            "Deploy the new model tonight?",
            "- A. Deploy from the branch.",
            "- B. Wait until you return.",
            "Recommended: A, since you test in the morning.",
            "If no reply: B.",
            "",
            "Reply like `Q1A`.",
        ]
    );
}

/// A session question past Q9 has no number to answer by. Its line
/// under `Held:` gives the ID that `hub answer --wait` takes, so the
/// hub can still answer it.
#[test]
fn run_waiting_lists_held_session_question_id() {
    let mut test_tools = TestTools::new();
    let cards = &mut test_tools.cards;
    for day in 1..=9 {
        let key = format!("DEMO-KB-{day:03}");
        add_question_card(cards, &key, Stage::Active, "Pick", Some(day));
    }
    ask_session_question(&mut test_tools);

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    let last_lines = &outcome.lines[outcome.lines.len() - 3..];
    assert_eq!(outcome.lines[0], "10 wait on you: 10 questions.");
    assert_eq!(
        last_lines,
        [
            "Held: 1 question, shown once Q1 to Q9 are answered.",
            "- sq:1 (docs-fix) Deploy tonight?",
            "Reply like `Q1A`.",
        ]
    );
}

/// A closed tab must not take the reason the session waited for with
/// it. Both kinds of wait stay saved and print, marked `session
/// gone`, until the user ends them.
#[test]
fn run_waiting_keeps_gone_sessions_wait() {
    let mut test_tools = TestTools::new();
    set_session_flag(&mut test_tools, None);
    ask_session_question(&mut test_tools);
    test_tools.herdr.agents.clear();

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        find_title_lines(&outcome.lines),
        ["**Q1. Deploy tonight? (docs-fix, session gone, asked 2026-12-14)**"]
    );
    assert_eq!(
        find_tab_lines(&outcome.lines),
        ["tab docs-fix: needs the API key (session gone)"]
    );
    assert_eq!(read_saved_waits(test_tools.state_folder()).len(), 2);
}

/// A parked session has no tab, but it can be reopened, so its wait
/// still has a session to answer. Printing `session gone` for it
/// would tell the user to end a wait that is not over.
#[test]
fn run_waiting_shows_parked_session_not_gone() {
    let mut test_tools = TestTools::new();
    set_session_flag(&mut test_tools, None);
    test_tools.herdr.agents.clear();
    let parked = test_tools.state_folder().join("hub/parked");
    fs::create_dir_all(&parked).unwrap();
    let record = r#"{"name":"docs-fix","session_id":"ses_001","card":"DEMO-KB-001","workspace_label":"DEMO-KB-001 docs","parked_at":"2026-12-14T18:00:00Z"}"#;
    fs::write(parked.join("docs-fix.json"), record).unwrap();

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines.last().unwrap(),
        "tab docs-fix: needs the API key (go docs-fix, 0m)"
    );
}

/// A parked record that cannot be opened may still be a parked
/// session's. Its wait must keep its `go` line, or `session gone`
/// tells the user to end a wait that is not over.
#[test]
fn run_waiting_keeps_session_with_unopened_record() {
    let mut test_tools = TestTools::new();
    set_session_flag(&mut test_tools, None);
    test_tools.herdr.agents.clear();
    // A folder in the record's place makes the read of the record fail.
    let record = test_tools.state_folder().join("hub/parked/docs-fix.json");
    fs::create_dir_all(&record).unwrap();

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines.last().unwrap(),
        "tab docs-fix: needs the API key (go docs-fix, 0m)"
    );
}

/// A flagged session is marked in Herdr and has a saved flag wait. It
/// must print once, with its reason, or the user reads one session
/// twice and one of the two lines gives no cause.
#[test]
fn run_waiting_lists_flagged_session_once() {
    let mut test_tools = TestTools::new();
    set_session_flag(&mut test_tools, None);
    // The Herdr double sets no mark, so the test sets the one a flag leaves.
    test_tools.herdr.agents[0].marked = true;

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "1 wait on you: 1 tab.",
            "tab docs-fix: needs the API key (go docs-fix, 0m)"
        ]
    );
}

/// A hub handoff starts a session that knows nothing of the flag, and
/// Herdr may not answer. The reason must still print, from the file
/// alone, or the user sees a mark and no cause. The wait is saved
/// under one run folder and read under none, since the file is one
/// for the PC and not one for each run.
#[test]
fn run_waiting_lists_flag_wait_without_herdr() {
    let mut test_tools = TestTools::new();
    set_session_flag(&mut test_tools, Some(Path::new("/runs/herdr-hub.one")));
    // A new Herdr double knows no session, and its one read fails.
    test_tools.herdr = InMemoryHerdr::default();
    let no_server = HerdrError::Failed("herdr: no server at /run/herdr.sock".to_owned());
    test_tools.herdr.fail_next("list_agents", no_server);

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(outcome.lines[0], "1 wait on you: 1 tab.");
    assert_eq!(
        outcome.lines[1],
        "tab docs-fix: needs the API key (go docs-fix, 0m)"
    );
    assert!(outcome.lines[2].starts_with("Sessions could not be read: "));
}

/// A reply key from an older message names a number the user saw.
/// Going on with no session question while the session waits file
/// cannot be read would end the batch and number from Q1 again, so
/// the key could land on another question.
#[test]
fn run_waiting_keeps_numbers_when_waits_unreadable() {
    let mut test_tools = TestTools::new();
    let cards = &mut test_tools.cards;
    add_question_card(cards, "DEMO-KB-001", Stage::Active, "Pick a name", Some(21));
    ask_session_question(&mut test_tools);
    let now = make_time_1830();
    run_waiting(&test_tools.tools(), &now).unwrap();
    // The card question is answered, and the file is damaged for one run.
    test_tools.cards.card_notes.remove("DEMO-KB-001");
    let file = test_tools.state_folder().join("hub/session-waits.json");
    let saved = fs::read_to_string(&file).unwrap();
    fs::write(&file, "{").unwrap();

    let unreadable = run_waiting(&test_tools.tools(), &now).unwrap();
    fs::write(&file, saved).unwrap();
    let readable = run_waiting(&test_tools.tools(), &now).unwrap();

    assert_eq!(unreadable.lines.len(), 1);
    assert!(unreadable.lines[0].starts_with("Session waits could not be read: "));
    assert_eq!(
        find_title_lines(&readable.lines),
        ["**Q2. Deploy tonight? (docs-fix, asked 2026-12-14)**"]
    );
}

/// A number file saved before session questions had numbers names
/// each item by card key and card number alone. It must still read,
/// or `hub waiting` fails on every run until the user deletes it.
#[test]
fn run_waiting_keeps_numbers_from_older_file() {
    let mut test_tools = TestTools::new();
    let cards = &mut test_tools.cards;
    add_question_card(cards, "DEMO-KB-001", Stage::Active, "Pick a name", Some(21));
    let older_file =
        r#"{"numbers":[{"number":4,"key":"DEMO-KB-001","card_number":1,"title":"Pick a name"}]}"#;
    fs::write(test_tools.state_folder().join("questions.json"), older_file).unwrap();

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        find_title_lines(&outcome.lines),
        ["**Q4. Pick a name (DEMO-KB-001, asked 2026-11-21)**"]
    );
}

/// Saves a waiting proposal for a new card in the project `Demo`,
/// with the ID `id`.
fn save_proposal(test_tools: &TestTools, id: &str) {
    let proposal = Proposal {
        id: id.to_owned(),
        kind: ProposalKind::NewCard,
        state: ProposalState::Waiting,
        card: None,
        content_sha256: None,
        title: "Retry failed uploads".to_owned(),
        context: "An upload that fails is lost.".to_owned(),
        acceptance_criteria: vec!["A failed upload is tried again.".to_owned()],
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

/// A row for each proposal would push the questions off a phone
/// screen, so they print as one row. The first line must still count
/// each one, or the count and what `/qg` shows disagree.
#[test]
fn run_waiting_folds_proposals_into_one_row() {
    let test_tools = TestTools::new();
    save_proposal(&test_tools, "0a1b");
    save_proposal(&test_tools, "0a1c");

    let outcome = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines,
        ["2 wait on you: 2 proposals.", "ref 2 proposals /qg"]
    );
}
