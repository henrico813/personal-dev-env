mod common;

use hub::commands::picks::{run_picks, run_picks_add, run_picks_change};
use hub::external::cards::{CardKey, CardNote, OpenItem, Stage};
use hub::external::herdr::AgentStatus;
use hub::shared::HubError;

use common::{TestTools, make_agent};

/// The lines under the title of question Q3, with no `Pick:` line.
const QUESTION_LINES: [&str; 5] = [
    "Deploy the new model tonight?",
    "- A. Deploy from the branch.",
    "- B. Wait until you return.",
    "Recommended: A, since you test in the morning.",
    "If no reply: B.",
];

/// Doubles with the active card `DEMO-KB-007`, whose open question Q3
/// has `head` above `QUESTION_LINES`, and an auto hub named
/// `auto-hub-17` running in this pane.
fn make_tools_with_q3(head: &[&str]) -> TestTools {
    let lines = head.iter().chain(&QUESTION_LINES);
    let mut test_tools = TestTools::new();
    test_tools.cards.card_notes.insert(
        "DEMO-KB-007".to_owned(),
        CardNote {
            stage: Some(Stage::Active),
            open_questions: vec![OpenItem {
                number: 3,
                asked: Some("2026-12-14".parse().unwrap()),
                text: "Deploy tonight?".to_owned(),
                lines: lines.map(|line| (*line).to_owned()).collect(),
            }],
            ..CardNote::default()
        },
    );
    test_tools
        .herdr
        .agents
        .push(make_agent("auto-hub-17", AgentStatus::Working));
    test_tools.own_pane = Some("w1:auto-hub-17".to_owned());
    test_tools
}

/// The key of the card in `make_tools_with_q3`.
fn make_demo_key() -> CardKey {
    "DEMO-KB-007".parse().unwrap()
}

/// A hub turns an open question into a pick when the user goes away.
/// The pick is the recommended choice, sent to `card edit` as one
/// `Pick:` line under the item's title.
#[test]
fn run_picks_add_puts_pick_under_title() {
    let test_tools = make_tools_with_q3(&[]);

    let outcome = run_picks_add(&test_tools.tools(), &make_demo_key(), 3).unwrap();

    assert_eq!(
        outcome.lines,
        ["DEMO-KB-007 Q3 'Deploy tonight?' goes on with pick A"]
    );
    assert_eq!(
        *test_tools.cards.writes.borrow(),
        ["edit DEMO-KB-007 Q3: Deploy tonight?\n  Pick: A"]
    );
}

/// A second `Pick:` line would read as a hub's change with no Log
/// note, so an item with a `Pick:` line is refused before the card
/// changes.
#[test]
fn run_picks_add_refuses_item_with_pick() {
    let test_tools = make_tools_with_q3(&["Held: data-shape", "Pick: A"]);

    let error = run_picks_add(&test_tools.tools(), &make_demo_key(), 3).unwrap_err();

    assert!(matches!(error, HubError::NotDone(_)), "{error:?}");
    assert!(test_tools.cards.writes.borrow().is_empty());
}

/// The hub reads the echo to confirm the switch. Every reader takes
/// the pick from the first `Pick:` line, so the new line goes right
/// under the title. The Log note is the only record of who changed the
/// pick and why, so the user can judge the change when they answer.
#[test]
fn run_picks_change_writes_pick_and_note() {
    let test_tools = make_tools_with_q3(&["Pick: A"]);

    let outcome = run_picks_change(
        &test_tools.tools(),
        &make_demo_key(),
        3,
        "B",
        "the user's rule names B",
    )
    .unwrap();

    assert_eq!(
        outcome.lines,
        ["DEMO-KB-007 Q3 'Deploy tonight?' now goes on with pick B, changed from A"]
    );
    assert_eq!(
        *test_tools.cards.writes.borrow(),
        ["edit DEMO-KB-007 Q3: Deploy tonight?\n  Pick: B"]
    );
    assert_eq!(
        *test_tools.cards.notes.borrow(),
        [(
            "DEMO-KB-007".to_owned(),
            "pick-changed: Q3 from A to B by auto-hub-17: the user's rule names B".to_owned()
        )]
    );
}

/// A label no choice has, or one in another letter case, names nothing
/// the user can read. Changing to the current pick would log a change
/// from a choice to itself. Each is refused before the card changes.
#[test]
fn run_picks_change_refuses_unusable_label() {
    let cases = [
        ("no-choice", "C"),
        ("wrong-case", "b"),
        ("current-pick", "A"),
    ];
    for (name, label) in cases {
        let test_tools = make_tools_with_q3(&["Pick: A"]);

        let error = run_picks_change(
            &test_tools.tools(),
            &make_demo_key(),
            3,
            label,
            "the user's rule names it",
        )
        .unwrap_err();

        assert!(matches!(error, HubError::NotDone(_)), "{name}: {error:?}");
        assert!(test_tools.cards.writes.borrow().is_empty(), "{name}");
        assert!(test_tools.cards.notes.borrow().is_empty(), "{name}");
    }
}

/// `card note` writes the reason into the Log as given, so a second
/// line would land as a Log line of its own. A reason of two lines is
/// refused before any write.
#[test]
fn run_picks_change_needs_one_line_reason() {
    let test_tools = make_tools_with_q3(&["Pick: A"]);

    let error = run_picks_change(
        &test_tools.tools(),
        &make_demo_key(),
        3,
        "B",
        "first\nsecond",
    )
    .unwrap_err();

    let HubError::NotDone(message) = error else {
        panic!("expected NotDone, got {error:?}");
    };
    assert_eq!(message, "the reason must be one line of text");
    assert!(test_tools.cards.writes.borrow().is_empty());
    assert!(test_tools.cards.notes.borrow().is_empty());
}

/// When the note fails, the pick is changed already and a rerun is
/// refused. A silent exit 0 would leave a change nobody signed, so the
/// hub must hear that the note is missing.
#[test]
fn run_picks_change_says_when_note_failed() {
    let mut test_tools = make_tools_with_q3(&["Pick: A"]);
    test_tools.cards.note_error = Some("card: vault is offline".to_owned());

    let error = run_picks_change(
        &test_tools.tools(),
        &make_demo_key(),
        3,
        "B",
        "the user's rule names B",
    )
    .unwrap_err();

    assert_eq!(error.exit_code(), 1);
    assert!(
        error.to_string().contains("the Log note was not added"),
        "{error}"
    );
    assert_eq!(
        *test_tools.cards.writes.borrow(),
        ["edit DEMO-KB-007 Q3: Deploy tonight?\n  Pick: B"]
    );
}

/// Doubles from `make_tools_with_q3` with the card listed as active, so
/// `run_picks` finds its items.
fn make_listed_tools_with_q3(head: &[&str]) -> TestTools {
    let mut test_tools = make_tools_with_q3(head);
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Active);
    test_tools
}

/// The user replies `P1B` with the number `hub picks` showed. Only
/// picks get P numbers, from P1, so the question on `DEMO-KB-008` is
/// left out.
#[test]
fn run_picks_lists_picks_numbered_from_one() {
    let mut test_tools = make_listed_tools_with_q3(&["Pick: A"]);
    let cards = &mut test_tools.cards;
    let note = cards.card_notes.get_mut("DEMO-KB-007").unwrap();
    note.open_questions.push(OpenItem {
        number: 5,
        asked: Some("2026-12-15".parse().unwrap()),
        text: "Rename the flag?".to_owned(),
        lines: ["Pick: B", "- A. Keep it.", "- B. Rename it."]
            .map(str::to_owned)
            .to_vec(),
    });
    cards.stages.insert("DEMO-KB-008".to_owned(), Stage::Active);
    cards.card_notes.insert(
        "DEMO-KB-008".to_owned(),
        CardNote {
            stage: Some(Stage::Active),
            open_questions: vec![OpenItem {
                number: 1,
                asked: Some("2026-12-10".parse().unwrap()),
                text: "Is the cache needed?".to_owned(),
                lines: ["- A. Yes.", "- B. No."].map(str::to_owned).to_vec(),
            }],
            ..CardNote::default()
        },
    );

    let outcome = run_picks(&test_tools.tools()).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "2 picks went ahead without you.",
            "",
            "**P1. Deploy tonight? (DEMO-KB-007, asked 2026-12-14)**",
            "Went ahead on A.",
            "Deploy the new model tonight?",
            "- A. Deploy from the branch.",
            "- B. Wait until you return.",
            "Recommended: A, since you test in the morning.",
            "If no reply: B.",
            "",
            "**P2. Rename the flag? (DEMO-KB-007, asked 2026-12-15)**",
            "Went ahead on B.",
            "- A. Keep it.",
            "- B. Rename it.",
            "",
            "Reply like `P1B` to change one, or `P1A` to keep it.",
        ]
    );
}

/// Only P1 to P9 fit a one-digit reply, so a tenth pick waits for a
/// later list. A `Not shown` line counts the rest, or the user would
/// think every pick was shown.
#[test]
fn run_picks_counts_picks_past_p9() {
    let mut test_tools = make_listed_tools_with_q3(&["Pick: A"]);
    let note = test_tools.cards.card_notes.get_mut("DEMO-KB-007").unwrap();
    for number in 4..13 {
        note.open_questions.push(OpenItem {
            number,
            asked: Some("2026-12-15".parse().unwrap()),
            text: format!("Pick {number}?"),
            lines: ["Pick: A", "- A. Yes.", "- B. No."]
                .map(str::to_owned)
                .to_vec(),
        });
    }

    let outcome = run_picks(&test_tools.tools()).unwrap();

    assert_eq!(outcome.lines[0], "10 picks went ahead without you.");
    assert_eq!(
        outcome.lines[outcome.lines.len() - 2],
        "Not shown: 1 pick, shown once P1 to P9 are answered."
    );
}

/// A second `Pick:` line means a hub switched the pick. The list names
/// the old choice, so the user knows the work left the choice it first
/// went ahead on.
#[test]
fn run_picks_names_changed_picks_old_choice() {
    let test_tools = make_listed_tools_with_q3(&["Pick: B", "Pick: A"]);

    let picks = run_picks(&test_tools.tools()).unwrap();

    assert_eq!(
        picks.lines[2..4],
        [
            "**P1. Deploy tonight? (DEMO-KB-007, asked 2026-12-14)**",
            "Went ahead on B. A hub changed the pick from A.",
        ]
    );
}
