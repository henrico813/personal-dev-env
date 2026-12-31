//! Tests of `hub brief`.

use std::fs;

use hub::decisions::briefing::run_brief;
use hub::external::cards::{BlockedCard, CardBoardCounts, CardNote, OpenItem, Stage};
use hub::external::herdr::AgentStatus;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use crate::common::{OpenCodeRow, TestTools, make_agent, write_opencode_db};

/// The user decides from this one message, often away from the
/// desk. Hubs once named questions by number alone and the user
/// had to ask what they were, so every line of each card's open
/// question prints, after the board line and the pull requests.
/// A hand-typed item with no date
/// says `undated`, so the user still knows which one it is.
#[test]
fn run_brief_prints_board_reviews_then_questions() {
    let mut test_tools = TestTools::new();
    test_tools.cards.board = Some(CardBoardCounts {
        active: 5,
        in_review: 19,
        active_limit: 8,
        in_review_limit: 6,
    });
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Active);
    test_tools.cards.card_notes.insert(
        "DEMO-KB-007".to_owned(),
        CardNote {
            project: "Demo".to_owned(),
            open_questions: vec![
                OpenItem {
                    number: 2,
                    asked: Some("2026-11-21".parse().unwrap()),
                    text: "New model overnight".to_owned(),
                    lines: vec![
                        "Deploy the new model tonight?".to_owned(),
                        "- A. Deploy from the branch.".to_owned(),
                        "- B. Wait until you return.".to_owned(),
                        "Recommended: A, since you test in the morning.".to_owned(),
                        "If no reply: B.".to_owned(),
                    ],
                },
                OpenItem {
                    number: 3,
                    asked: None,
                    text: "Keep the old logs?".to_owned(),
                    lines: vec![],
                },
            ],
            ..CardNote::default()
        },
    );
    fs::write(
        test_tools.run_path().join("reviews.md"),
        "# PRs\n\n| #1 | Fix |\n",
    )
    .unwrap();

    let outcome = run_brief(&test_tools.tools(), &test_tools.run(), Timestamp::now()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "board active 5 of 8, in-review 19 of 6; 2 questions",
            "",
            "# PRs",
            "",
            "| #1 | Fix |",
            "",
            "Question DEMO-KB-007 Q2, asked 2026-11-21: New model overnight",
            "Deploy the new model tonight?",
            "- A. Deploy from the branch.",
            "- B. Wait until you return.",
            "Recommended: A, since you test in the morning.",
            "If no reply: B.",
            "",
            "Question DEMO-KB-007 Q3, undated: Keep the old logs?",
        ]
    );
}

/// The Python hub printed `Nothing waits on the user.` when nothing
/// waits, and the user reads it as the all-clear. Without it the
/// brief is a bare board line that looks cut off.
#[test]
fn run_brief_says_when_nothing_waits() {
    let mut test_tools = TestTools::new();
    test_tools.cards.board = Some(CardBoardCounts {
        active: 3,
        in_review: 0,
        active_limit: 8,
        in_review_limit: 6,
    });

    let outcome = run_brief(&test_tools.tools(), &test_tools.run(), Timestamp::now()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "board active 3 of 8, in-review 0 of 6; 0 questions",
            "",
            "Nothing waits on the user.",
        ]
    );
}

/// Cards that wait on another team are news the user may chase in a
/// standup, never a decision. If they read as waiting on the user, the
/// all-clear would vanish and the user would hunt for a step that is
/// not theirs.
#[test]
fn run_brief_shows_blocked_cards_without_action() {
    let mut test_tools = TestTools::new();
    test_tools.cards.board = Some(CardBoardCounts {
        active: 3,
        in_review: 0,
        active_limit: 8,
        in_review_limit: 6,
    });
    test_tools.cards.blocked = vec![
        BlockedCard {
            key: "DEMO-KB-003".parse().unwrap(),
            days: 8,
            title: "Retry failed uploads".to_owned(),
            reason: "platform team's review".to_owned(),
        },
        BlockedCard {
            key: "DEMO-KB-009".parse().unwrap(),
            days: 1,
            title: "Add a cache".to_owned(),
            reason: String::new(),
        },
    ];

    let outcome = run_brief(&test_tools.tools(), &test_tools.run(), Timestamp::now()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "board active 3 of 8, in-review 0 of 6; 0 questions",
            "blocked 2, oldest 8 days",
            "",
            "Nothing waits on the user.",
            "",
            "Blocked (no action needed)",
            "- DEMO-KB-003, 8 days",
            "  Retry failed uploads",
            "  platform team's review",
            "- DEMO-KB-009, 1 day",
            "  Add a cache",
        ]
    );
}

/// The user reads `Nothing waits on the user.` as the all-clear. When
/// `card` cannot list the open questions, one may still wait, so the
/// brief names the failure and never gives the all-clear.
#[test]
fn run_brief_reports_failed_question_read() {
    let mut test_tools = TestTools::new();
    test_tools.cards.board = Some(CardBoardCounts {
        active: 3,
        in_review: 0,
        active_limit: 8,
        in_review_limit: 6,
    });
    test_tools.cards.read_error = Some("card: list failed".to_owned());

    let outcome = run_brief(&test_tools.tools(), &test_tools.run(), Timestamp::now()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "board active 3 of 8, in-review 0 of 6; questions unread",
            "",
            "questions: card: list failed",
        ]
    );
}

/// Hubs told the user an approval waited after it had run or expired,
/// because they repeated an old line. The brief reads each request
/// file fresh, so it names only pending requests with the time left,
/// and drops a pending request past the four-hour expiry.
#[test]
fn run_brief_lists_only_live_pending_approvals() {
    let mut test_tools = TestTools::new();
    test_tools.cards.board = Some(CardBoardCounts {
        active: 3,
        in_review: 0,
        active_limit: 8,
        in_review_limit: 6,
    });
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir(&requests).unwrap();
    let now: Timestamp = "2026-11-16T10:00:00Z".parse().unwrap();
    let write_request = |id: &str, state: &str, changed_age: SignedDuration, card: Value| {
        let request = json!({
            "version": 1,
            "id": id,
            "state": state,
            "card": card,
            "updated": (now - changed_age).to_string(),
        });
        fs::write(requests.join(format!("{id}.json")), request.to_string()).unwrap();
    };
    write_request(
        "0016cdaa",
        "pending",
        SignedDuration::from_mins(168),
        json!({"action": "merge", "target": "#515", "where": "demo/app"}),
    );
    write_request(
        "0096efbb",
        "pending",
        SignedDuration::from_hours(5),
        json!({"action": "create PR", "target": "", "where": "demo/app"}),
    );
    write_request(
        "00c8be58",
        "ran",
        SignedDuration::from_mins(10),
        json!({"action": "merge", "target": "#20", "where": "demo/app"}),
    );

    let outcome = run_brief(&test_tools.tools(), &test_tools.run(), now).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "board active 3 of 8, in-review 0 of 6; 0 questions",
            "",
            "approval A0016cd 1h12m left merge #515, demo/app",
        ]
    );
}

/// A newer pdev's request may wait on the user, and this hub cannot
/// read it. Without the count line the brief says nothing waits, and
/// the user never learns to update the hub.
#[test]
fn run_brief_counts_requests_needing_newer_hub() {
    let test_tools = TestTools::new();
    let requests = test_tools.state_folder().join("approval");
    fs::create_dir(&requests).unwrap();
    let now: Timestamp = "2026-11-16T10:00:00Z".parse().unwrap();
    let write_newer_request = |id: &str, changed_age: SignedDuration| {
        let request = json!({
            "version": 2,
            "id": id,
            "state": "pending",
            "updated": (now - changed_age).to_string(),
        });
        fs::write(requests.join(format!("{id}.json")), request.to_string()).unwrap();
    };
    write_newer_request("0016cdaa", SignedDuration::from_mins(90));
    write_newer_request("0096efbb", SignedDuration::from_hours(5));

    let one = run_brief(&test_tools.tools(), &test_tools.run(), now).unwrap();
    write_newer_request("00c8be58", SignedDuration::from_mins(10));
    let two = run_brief(&test_tools.tools(), &test_tools.run(), now).unwrap();

    assert_eq!(
        one.lines.last().unwrap(),
        "requests: 1 file needs a newer hub"
    );
    assert_eq!(
        two.lines.last().unwrap(),
        "requests: 2 files need a newer hub"
    );
}

/// The user often answers a question in the worker's own pane, and a
/// hub that asks it again makes them repeat themselves. So a question
/// whose card session got a message the user typed since the day it
/// was asked carries a `Check first:` line naming that session. The
/// session's start prompt, hub messages, in their older `From the
/// hub` form too, and watch prods are not the user's, and neither is
/// anything from before the ask.
#[test]
fn run_brief_flags_sessions_user_typed_in() {
    let mut test_tools = TestTools::new();
    let make_item = |text: &str| OpenItem {
        number: 1,
        asked: Some("2026-11-21".parse().unwrap()),
        text: text.to_owned(),
        lines: Vec::new(),
    };
    let vault = CardNote {
        project: "Demo".to_owned(),
        open_questions: vec![make_item("Keep the demo folder in nobs?")],
        sessions: vec!["ses_old".to_owned(), "ses_new".to_owned()],
        ..CardNote::default()
    };
    let patch = CardNote {
        project: "Demo".to_owned(),
        open_questions: vec![make_item("Commit the fix after the merge?")],
        sessions: vec!["ses_fix".to_owned()],
        ..CardNote::default()
    };
    for key in ["DEMO-320", "DEMO-323"] {
        test_tools
            .cards
            .stages
            .insert(key.to_owned(), Stage::Active);
    }
    test_tools
        .cards
        .card_notes
        .insert("DEMO-320".to_owned(), vault);
    test_tools
        .cards
        .card_notes
        .insert("DEMO-323".to_owned(), patch);
    let mut worker = make_agent("demo-320-design-10", AgentStatus::Idle);
    worker.session_id = Some("ses_new".to_owned());
    test_tools.herdr.agents = vec![worker];
    let parse_millis = |text: &str| text.parse::<Timestamp>().unwrap().as_millisecond();
    let make_user_row = |session, time, text| OpenCodeRow {
        session,
        kind: "user",
        updated_ms: parse_millis(time),
        data: json!({ "text": text }),
    };
    write_opencode_db(
        &test_tools.build_opencode_path(),
        &[
            make_user_row(
                "ses_old",
                "2026-11-19T09:00:00Z",
                "Read the handoff at a.md",
            ),
            make_user_row("ses_old", "2026-11-19T12:00:00Z", "keep it"),
            make_user_row(
                "ses_new",
                "2026-11-21T12:00:00Z",
                "Read the handoff at b.md",
            ),
            make_user_row("ses_new", "2026-11-21T13:00:00Z", "hub: the user is away"),
            make_user_row(
                "ses_new",
                "2026-11-21T14:00:00Z",
                "hub watch: you have been idle",
            ),
            make_user_row("ses_new", "2026-11-21T15:14:00Z", "On Q33: keep it out"),
            make_user_row(
                "ses_fix",
                "2026-11-21T12:00:00Z",
                "Read the handoff at c.md",
            ),
            make_user_row("ses_fix", "2026-11-21T13:00:00Z", "hub: commit after PR #8"),
            make_user_row(
                "ses_fix",
                "2026-11-21T14:00:00Z",
                "From the hub: PR #8 merged",
            ),
        ],
    );

    let outcome = run_brief(&test_tools.tools(), &test_tools.run(), Timestamp::now()).unwrap();

    let typed = "2026-11-21T15:14:00Z"
        .parse::<Timestamp>()
        .unwrap()
        .to_zoned(TimeZone::system())
        .strftime("%Y-%m-%d %H:%M")
        .to_string();
    let questions: Vec<&str> = outcome
        .lines
        .iter()
        .map(String::as_str)
        .filter(|line| line.starts_with("Question ") || line.starts_with("Check first"))
        .collect();
    assert_eq!(
        questions,
        [
            "Question DEMO-320 Q1, asked 2026-11-21: Keep the demo folder in nobs?",
            &format!("Check first: the user wrote in demo-320-design-10 {typed}"),
            "Question DEMO-323 Q1, asked 2026-11-21: Commit the fix after the merge?",
        ]
    );
}
