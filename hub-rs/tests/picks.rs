mod common;

use hub::commands::picks::{run_picks, run_picks_add, run_picks_change};
use hub::commands::waiting::run_waiting;
use hub::external::cards::{CardKey, CardNote, OpenItem, Stage};
use hub::external::herdr::AgentStatus;
use hub::shared::HubError;

use common::{TestTools, make_agent, make_time_1830};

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
/// `auto-hub-17` running in this pane, whose live run lists the card.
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
    test_tools.write_auto_run("auto-hub-17", "DEMO-KB-007");
    test_tools
}

/// The key of the card in `make_tools_with_q3`.
fn make_demo_key() -> CardKey {
    "DEMO-KB-007".parse().unwrap()
}

/// A hub turns a question already open into a pick when the user goes
/// away. The pick must be the recommendation, under the item's title,
/// so the item keeps its Q number, date and lines.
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
/// note, so an item that is a pick already is refused before the card
/// changes.
#[test]
fn run_picks_add_refuses_item_with_pick() {
    let test_tools = make_tools_with_q3(&["Held: data-shape", "Pick: A"]);

    let error = run_picks_add(&test_tools.tools(), &make_demo_key(), 3).unwrap_err();

    assert!(matches!(error, HubError::NotDone(_)), "{error:?}");
    assert!(test_tools.cards.writes.borrow().is_empty());
}

/// While the user is here, a kanban hub must leave a question waiting
/// for the user. With the run's hub gone from Herdr, the card is on no
/// live run, so the item is refused before the card changes.
#[test]
fn run_picks_add_refused_while_here() {
    let mut test_tools = make_tools_with_q3(&[]);
    test_tools.herdr.agents.clear();

    let error = run_picks_add(&test_tools.tools(), &make_demo_key(), 3).unwrap_err();

    assert_eq!(error.exit_code(), 3);
    assert!(
        error.to_string().starts_with("The user is here:"),
        "{error}"
    );
    assert!(test_tools.cards.writes.borrow().is_empty());
}

/// The echo names the new and old picks, and `card edit` gets the new
/// `Pick:` line. `card edit` puts it first under the title, the line
/// every reader builds on.
#[test]
fn run_picks_change_echoes_and_writes_pick() {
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
}

/// The Log note is the only record of who changed a pick and why, so
/// the user can judge the change when they answer.
#[test]
fn run_picks_change_notes_who_changed_it() {
    let test_tools = make_tools_with_q3(&["Pick: A"]);

    run_picks_change(
        &test_tools.tools(),
        &make_demo_key(),
        3,
        "B",
        "the user's rule names B",
    )
    .unwrap();

    assert_eq!(
        *test_tools.cards.notes.borrow(),
        [(
            "DEMO-KB-007".to_owned(),
            "pick-changed: Q3 from A to B by auto-hub-17: the user's rule names B".to_owned()
        )]
    );
}

/// A label no choice has, or one in another letter case, names nothing
/// the user can read. The current pick again would say the pick changed
/// from itself. Each is refused before the card changes.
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
/// line would land as a Log line of its own, and an empty reason
/// leaves a change nobody can judge. Both are refused before any write.
#[test]
fn run_picks_change_needs_one_line_reason() {
    let cases = [("empty", " "), ("two-lines", "first\nsecond")];
    for (name, reason) in cases {
        let test_tools = make_tools_with_q3(&["Pick: A"]);

        let error =
            run_picks_change(&test_tools.tools(), &make_demo_key(), 3, "B", reason).unwrap_err();

        let HubError::NotDone(message) = error else {
            panic!("{name}: expected NotDone, got {error:?}");
        };
        assert_eq!(message, "the reason must be one line of text", "{name}");
        assert!(test_tools.cards.writes.borrow().is_empty(), "{name}");
        assert!(test_tools.cards.notes.borrow().is_empty(), "{name}");
    }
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

/// Only an auto hub checks a worker's pick, so a card on no live auto
/// run's list keeps its pick, whether the user is here or away. A
/// kanban hub could otherwise change a pick no second session checked.
#[test]
fn run_picks_change_refused_off_live_run() {
    let cases = [("here", None), ("away", Some("away.json"))];
    for (name, away_sample) in cases {
        let mut test_tools = make_tools_with_q3(&["Pick: A"]);
        test_tools.herdr.agents.clear();
        if let Some(sample) = away_sample {
            test_tools.save_away_sample(sample);
        }

        let error = run_picks_change(
            &test_tools.tools(),
            &make_demo_key(),
            3,
            "B",
            "the user's rule names B",
        )
        .unwrap_err();

        assert_eq!(error.exit_code(), 3, "{name}");
        assert_eq!(
            error.to_string(),
            "DEMO-KB-007 is on no live auto run's list: only an auto hub changes a pick.",
            "{name}"
        );
        assert!(test_tools.cards.writes.borrow().is_empty(), "{name}");
        assert!(test_tools.cards.notes.borrow().is_empty(), "{name}");
    }
}

/// Doubles from `make_tools_with_q3` with the card listed as active, so
/// `run_picks` and `run_waiting` find its items.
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
/// later list. The count line says so, or the user would think every
/// pick was shown.
#[test]
fn run_picks_lists_count_past_p9() {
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

/// A pick a hub changed still goes on without the user, so it stays in
/// the picks list and out of `hub waiting`. The list names the old
/// choice, so the user knows the work no longer follows the asker's
/// recommendation.
#[test]
fn run_picks_lists_changed_pick_as_pick() {
    let test_tools = make_listed_tools_with_q3(&["Pick: B", "Pick: A"]);

    let picks = run_picks(&test_tools.tools()).unwrap();
    let waiting = run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    assert_eq!(
        picks.lines[2..4],
        [
            "**P1. Deploy tonight? (DEMO-KB-007, asked 2026-12-14)**",
            "Went ahead on B. A hub changed the pick from A.",
        ]
    );
    assert_eq!(
        waiting.lines,
        [
            "No question waits on you.",
            "1 pick went ahead without you."
        ]
    );
}
