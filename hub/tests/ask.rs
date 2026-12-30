mod common;

use std::fs;

use hub::commands::ask::{
    AskMode, WaitReason, WaitReply, run_answer, run_answer_number, run_answer_pick,
    run_answer_wait, run_ask, run_ask_session,
};
use hub::commands::flag::run_flag;
use hub::commands::picks::run_picks;
use hub::commands::waiting::run_waiting;
use hub::external::cards::{CardKey, CardNote, OpenItem, Stage};
use hub::external::herdr::AgentStatus;
use hub::shared::{AgentName, HubError};

use common::{QUESTION, TestTools, make_agent, make_time_1830, read_saved_waits, read_wait_log};

/// Doubles with the card `DEMO-KB-007`, which shows `note`.
fn make_tools_with_card(note: CardNote) -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools
        .cards
        .card_notes
        .insert("DEMO-KB-007".to_owned(), note);
    test_tools
}

/// The key of the card in `make_tools_with_card`.
fn make_demo_key() -> CardKey {
    "DEMO-KB-007".parse().unwrap()
}

/// Returns open question Q`number` asked on 2026-11-24, with `lines`
/// after its title.
fn make_item(number: u32, title: &str, lines: &[&str]) -> OpenItem {
    OpenItem {
        number,
        asked: Some("2026-11-24".parse().unwrap()),
        text: title.to_owned(),
        lines: lines.iter().map(|line| (*line).to_owned()).collect(),
    }
}

/// `card` keeps an entry whole only while each later line starts with
/// two spaces, so a split question loses its choices from `hub waiting`.
/// A card may hold several open questions, so an open one must not stop
/// a new one.
#[test]
fn run_ask_adds_whole_second_question() {
    let test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: vec![make_item(1, "Which bucket?", &[])],
        ..CardNote::default()
    });

    let outcome = run_ask(
        &test_tools.tools(),
        &make_demo_key(),
        QUESTION,
        AskMode::PickWhileAway,
    )
    .unwrap();

    assert_eq!(outcome.lines, ["DEMO-KB-007 asks 'Deploy tonight?'"]);
    assert_eq!(
        *test_tools.cards.writes.borrow(),
        ["add DEMO-KB-007 Open Questions: Deploy tonight?\n  \
          Deploy the new model tonight?\n  \
          - A. Deploy from the branch.\n  \
          - B. Wait until you return.\n  \
          Recommended: A, since you test in the morning.\n  \
          If no reply: B."]
    );
}

/// The user decides from the question alone, often on the phone, so
/// it needs its choices, a recommendation and what happens without a
/// reply. `hub ask` names what is missing and writes nothing, so the
/// card never holds half a question.
#[test]
fn run_ask_refuses_incomplete_question() {
    let test_tools = make_tools_with_card(CardNote::default());
    let text = "## Deploy?\nDeploy now?\n- A. Yes\n- B. No\nIf no reply: B.\n";

    let error = run_ask(
        &test_tools.tools(),
        &make_demo_key(),
        text,
        AskMode::PickWhileAway,
    )
    .unwrap_err();

    let HubError::NotDone(message) = error else {
        panic!("expected NotDone, got {error:?}");
    };
    assert_eq!(message, "question 'Deploy?': no Recommended: line");
    assert!(test_tools.cards.writes.borrow().is_empty());
}

/// Only `hub ask` itself and `hub picks add` file a pick, after checking that
/// the recommendation names one choice. A `Pick:` line in the question
/// file, indented or not, would skip that check and hide the question
/// from `hub waiting`.
#[test]
fn run_ask_refuses_pick_line_in_question() {
    let cases = [("unindented", "Pick: A"), ("indented", "  Pick: A")];
    for (name, pick_line) in cases {
        let test_tools = make_tools_with_card(CardNote::default());
        let text = format!(
            "## Deploy?\n{pick_line}\nDeploy now?\n- A. Yes\n- B. No\n\
             Recommended: A\nIf no reply: B.\n"
        );

        let result = run_ask(
            &test_tools.tools(),
            &make_demo_key(),
            &text,
            AskMode::PickWhileAway,
        );

        let Err(HubError::NotDone(message)) = result else {
            panic!("{name}: expected NotDone, got {result:?}");
        };
        assert_eq!(
            message,
            "question 'Deploy?': has a Pick: or Held: line; remove it and pass --pick to make a pick",
            "{name}"
        );
        assert!(test_tools.cards.writes.borrow().is_empty(), "{name}");
    }
}

/// Workers already write questions whose choices have no labels, such
/// as `- yes` and `- no`. `hub ask` must keep taking them, or a worker's
/// question never reaches the user.
#[test]
fn run_ask_accepts_unlabelled_choices() {
    let test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        ..CardNote::default()
    });
    let text = "## Ship it?\nShip the build today?\n- yes\n- no\n\
                Recommended: yes\nIf no reply: no\n";

    let outcome = run_ask(
        &test_tools.tools(),
        &make_demo_key(),
        text,
        AskMode::PickWhileAway,
    )
    .unwrap();

    assert_eq!(outcome.lines, ["DEMO-KB-007 asks 'Ship it?'"]);
}

/// `hub waiting` lists no question on a draft card, so a question
/// saved there would never reach the user. `hub ask` refuses it and
/// writes nothing.
#[test]
fn run_ask_refuses_draft_card() {
    let test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Draft),
        ..CardNote::default()
    });

    let error = run_ask(
        &test_tools.tools(),
        &make_demo_key(),
        QUESTION,
        AskMode::PickWhileAway,
    )
    .unwrap_err();

    let HubError::NotDone(message) = error else {
        panic!("expected NotDone, got {error:?}");
    };
    assert_eq!(
        message,
        "DEMO-KB-007 is in draft; the hub lists questions only on todo, \
         active, in-review or blocked cards"
    );
    assert!(test_tools.cards.writes.borrow().is_empty());
}

/// A done or dropped card needs no answer, so `hub ask` refuses it and
/// writes nothing, naming the stages whose cards list questions.
#[test]
fn run_ask_refuses_done_card() {
    let test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Done),
        ..CardNote::default()
    });

    let error = run_ask(
        &test_tools.tools(),
        &make_demo_key(),
        QUESTION,
        AskMode::PickWhileAway,
    )
    .unwrap_err();

    let HubError::NotDone(message) = error else {
        panic!("expected NotDone, got {error:?}");
    };
    assert_eq!(
        message,
        "DEMO-KB-007 is in done; the hub lists questions only on todo, \
         active, in-review or blocked cards"
    );
    assert!(test_tools.cards.writes.borrow().is_empty());
}

/// A rerun of `hub ask` after a timeout or a handoff must not add a
/// second copy, which would stay listed after the user answers the
/// first.
#[test]
fn run_ask_refuses_same_open_question() {
    let test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: vec![make_item(6, "Deploy tonight?", &[])],
        ..CardNote::default()
    });

    let error = run_ask(
        &test_tools.tools(),
        &make_demo_key(),
        QUESTION,
        AskMode::PickWhileAway,
    )
    .unwrap_err();

    let HubError::NotDone(message) = error else {
        panic!("expected NotDone, got {error:?}");
    };
    assert_eq!(message, "DEMO-KB-007 already asks 'Deploy tonight?' as Q6");
    assert!(test_tools.cards.writes.borrow().is_empty());
}

/// A pick lets the work go on before the user answers. `--pick` takes
/// it from the asker's `Recommended:` line and puts it right under the
/// title, where `hub` reads it. While the user is away, a hub may file
/// one for a card on no auto run. The pick adds nothing to Decisions,
/// since it is never the user's answer.
#[test]
fn run_ask_files_pick_while_away() {
    let test_tools = make_tools_with_active_card();
    test_tools.save_away_sample("away.json");

    let outcome = run_ask(
        &test_tools.tools(),
        &make_demo_key(),
        QUESTION,
        AskMode::Pick,
    )
    .unwrap();

    assert_eq!(
        outcome.lines,
        ["DEMO-KB-007 asks 'Deploy tonight?', and goes on with pick A"]
    );
    assert_eq!(
        *test_tools.cards.writes.borrow(),
        ["add DEMO-KB-007 Open Questions: Deploy tonight?\n  \
          Pick: A\n  \
          Deploy the new model tonight?\n  \
          - A. Deploy from the branch.\n  \
          - B. Wait until you return.\n  \
          Recommended: A, since you test in the morning.\n  \
          If no reply: B."]
    );
}

/// `Recommended: A separate card` starts with the letter of choice A
/// and recommends neither choice. A pick made from it would build on a
/// choice nobody recommended, so the question is refused before the
/// card changes.
#[test]
fn run_ask_with_pick_refuses_lookalike_label() {
    let test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        ..CardNote::default()
    });
    let text = "## Where does it go?\nWhere does the fix go?\n\
                - A. In this card.\n- B. In the parser card.\n\
                Recommended: A separate card\nIf no reply: A.\n";

    let error = run_ask(&test_tools.tools(), &make_demo_key(), text, AskMode::Pick).unwrap_err();

    let HubError::NotDone(message) = error else {
        panic!("expected NotDone, got {error:?}");
    };
    assert!(message.contains("names no single choice"), "{message}");
    assert!(test_tools.cards.writes.borrow().is_empty());
}

/// Doubles with the active card `DEMO-KB-007` and no open question.
fn make_tools_with_active_card() -> TestTools {
    make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        ..CardNote::default()
    })
}

/// While the user is here, a kanban hub must ask a plain question, so
/// the work waits for the user. A live auto run covers only the cards
/// under `## Run` of its `approved.md`, so a pick on any other card is
/// refused before the card changes.
#[test]
fn run_ask_with_pick_refused_while_here() {
    let mut test_tools = make_tools_with_active_card();
    test_tools.write_auto_run("auto-hub-3", "DEMO-KB-008");
    let hub = make_agent("auto-hub-3", AgentStatus::Working);
    test_tools.herdr.agents.push(hub);

    let error = run_ask(
        &test_tools.tools(),
        &make_demo_key(),
        QUESTION,
        AskMode::Pick,
    )
    .unwrap_err();

    assert_eq!(error.exit_code(), 3);
    assert_eq!(
        error.to_string(),
        "The user is here: ask a plain question. \
         Picks are for auto runs and for while the user is away."
    );
    assert!(test_tools.cards.writes.borrow().is_empty());
}

/// An auto run's worker builds on picks whether the user is here or
/// away, so a card under `## Run` of a run whose hub Herdr lists takes
/// a pick while the user is here. A kanban hub often runs beside the
/// auto run, and its run has no `approved.md`. That run must not end
/// the search, or every worker's pick would be refused.
#[test]
fn run_ask_files_pick_on_live_run() {
    let mut test_tools = make_tools_with_active_card();
    test_tools.write_kanban_run("kanban-hub-7");
    test_tools.write_auto_run("auto-hub-3", "DEMO-KB-007");
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-7", AgentStatus::Idle),
        make_agent("auto-hub-3", AgentStatus::Working),
    ];

    let outcome = run_ask(
        &test_tools.tools(),
        &make_demo_key(),
        QUESTION,
        AskMode::Pick,
    )
    .unwrap();

    assert_eq!(
        outcome.lines,
        ["DEMO-KB-007 asks 'Deploy tonight?', and goes on with pick A"]
    );
    assert_eq!(test_tools.cards.writes.borrow().len(), 1);
}

/// While the user is away, a question with one recommended choice
/// must let its work go on with no flag from the asker. Otherwise the
/// work stops until the user is back, which the user never wants.
/// `run_ask_adds_whole_second_question` shows the plain question while
/// the user is here.
#[test]
fn run_ask_picks_by_default_while_away() {
    let test_tools = make_tools_with_active_card();
    test_tools.save_away_sample("away.json");

    let mode = AskMode::PickWhileAway;
    let outcome = run_ask(&test_tools.tools(), &make_demo_key(), QUESTION, mode).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "DEMO-KB-007 asks 'Deploy tonight?', and goes on with pick A",
            "The user is away, so the work goes",
            "on with A until the user answers."
        ]
    );
    let writes = test_tools.cards.writes.borrow();
    assert!(
        writes[0].contains("Deploy tonight?\n  Pick: A\n"),
        "{writes:?}"
    );
}

/// A merge waits for the user even while they are away. `--wait` files
/// a plain question with no `Pick:` line, so the work stops, and says
/// why. A pick here would merge without the user's word.
#[test]
fn run_ask_with_wait_files_plain_question() {
    let test_tools = make_tools_with_active_card();
    test_tools.save_away_sample("away.json");

    let mode = AskMode::Wait(WaitReason::Merge);
    let outcome = run_ask(&test_tools.tools(), &make_demo_key(), QUESTION, mode).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "DEMO-KB-007 asks 'Deploy tonight?'",
            "The user is away, but this waits, as",
            "it asks about a merge."
        ]
    );
    let writes = test_tools.cards.writes.borrow();
    assert!(!writes[0].contains("Pick:"), "{writes:?}");
}

/// The card must keep the reason, as a `Held:` line. Without it, a
/// later `hub away` or `hub picks add` could turn a merge question
/// into a pick. The user is here, so the line does not depend on the
/// away state.
#[test]
fn run_ask_with_wait_saves_reason() {
    let test_tools = make_tools_with_active_card();

    let mode = AskMode::Wait(WaitReason::Merge);
    let outcome = run_ask(&test_tools.tools(), &make_demo_key(), QUESTION, mode).unwrap();

    assert_eq!(outcome.lines, ["DEMO-KB-007 asks 'Deploy tonight?'"]);
    let writes = test_tools.cards.writes.borrow();
    assert!(
        writes[0].contains("Deploy tonight?\n  Held: merge\n"),
        "{writes:?}"
    );
}

/// `Recommended: A separate card` names no choice, so a pick would
/// build on a choice nobody recommended. While the user is away the
/// question is still filed, as a plain one that waits, since a refusal
/// would leave the asker with no way to ask it.
#[test]
fn run_ask_waits_without_single_recommended_choice() {
    let test_tools = make_tools_with_active_card();
    test_tools.save_away_sample("away.json");
    let text = "## Where does it go?\nWhere does the fix go?\n\
                - A. In this card.\n- B. In the parser card.\n\
                Recommended: A separate card\nIf no reply: A.\n";

    let mode = AskMode::PickWhileAway;
    let outcome = run_ask(&test_tools.tools(), &make_demo_key(), text, mode).unwrap();

    assert_eq!(
        outcome.lines,
        [
            "DEMO-KB-007 asks 'Where does it go?'",
            "The user is away, but this waits.",
            "Recommended: names no single choice."
        ]
    );
    let writes = test_tools.cards.writes.borrow();
    assert!(!writes[0].contains("Pick:"), "{writes:?}");
}

/// The answer keeps the question beside it in Decisions, with its Q
/// number so `card` never reuses it, and a later reader sees what was
/// decided and why. Only the named item may go, since
/// removing another number or the first item deletes a question the
/// user has not answered.
#[test]
fn run_answer_moves_only_named_question() {
    let test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: vec![
            make_item(1, "Is the cache needed?", &["- A. Yes.", "- B. No."]),
            make_item(
                3,
                "Deploy tonight?",
                &[
                    "- A. Deploy from the branch.",
                    "- B. Wait until you return.",
                ],
            ),
        ],
        ..CardNote::default()
    });

    let outcome = run_answer(&test_tools.tools(), &make_demo_key(), 3, "A").unwrap();

    assert_eq!(
        outcome.lines,
        ["DEMO-KB-007 Q3 answered 'Deploy tonight?': A"]
    );
    assert_eq!(
        *test_tools.cards.writes.borrow(),
        [
            "add DEMO-KB-007 Decisions: Q3 asked 2026-11-24: Deploy tonight?\n  \
             - A. Deploy from the branch.\n  \
             - B. Wait until you return.\n  \
             Answer: A",
            "remove DEMO-KB-007 Q3",
        ]
    );
}

/// A failed Decisions write must leave the question open, or the user's
/// answer and the question are both lost.
#[test]
fn run_answer_failed_decision_keeps_question() {
    let mut test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: vec![make_item(3, "Deploy tonight?", &[])],
        ..CardNote::default()
    });
    test_tools.cards.add_error = Some("card: vault not mounted".to_owned());

    let error = run_answer(&test_tools.tools(), &make_demo_key(), 3, "A").unwrap_err();

    assert!(matches!(error, HubError::Card(_)), "got {error:?}");
    assert!(test_tools.cards.writes.borrow().is_empty());
}

/// When the removal fails after the answer is saved, the error must
/// say so, or a retried `hub answer` adds the answer to Decisions twice.
#[test]
fn run_answer_failed_removal_says_answer_saved() {
    let mut test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: vec![make_item(3, "Deploy tonight?", &[])],
        ..CardNote::default()
    });
    test_tools.cards.remove_error = Some("card: vault not mounted".to_owned());

    let error = run_answer(&test_tools.tools(), &make_demo_key(), 3, "A").unwrap_err();

    assert_eq!(
        error.to_string(),
        "added the answer to DEMO-KB-007 Decisions, but card: vault not mounted"
    );
    assert_eq!(
        *test_tools.cards.writes.borrow(),
        ["add DEMO-KB-007 Decisions: Q3 asked 2026-11-24: Deploy tonight?\n  Answer: A"]
    );
}

/// A hand edit between the hub's read and its removal can give Q3 to
/// another item, as a hand-typed item's number can shift. The hub
/// keeps the answer but must not remove a question the user did not
/// answer.
#[test]
fn run_answer_keeps_question_changed_since_read() {
    let mut test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: vec![make_item(3, "Deploy tonight?", &[])],
        ..CardNote::default()
    });
    test_tools.cards.notes_after_write.insert(
        "DEMO-KB-007".to_owned(),
        CardNote {
            stage: Some(Stage::Active),
            open_questions: vec![make_item(3, "Keep the old logs?", &[])],
            ..CardNote::default()
        },
    );

    let error = run_answer(&test_tools.tools(), &make_demo_key(), 3, "A").unwrap_err();

    assert_eq!(
        error.to_string(),
        "added the answer to DEMO-KB-007 Decisions, but DEMO-KB-007 Q3 \
         changed since the hub read it, so 'Deploy tonight?' stays open; \
         find its number with card show, then run card edit DEMO-KB-007 \
         \"Open Questions\" Q<n> --remove, never hub answer"
    );
    assert_eq!(
        *test_tools.cards.writes.borrow(),
        ["add DEMO-KB-007 Decisions: Q3 asked 2026-11-24: Deploy tonight?\n  Answer: A"]
    );
}

/// A hand-typed item has no `Q1:` head, so the answer's own `Q1:` line
/// in Decisions takes number 1 and the item becomes Q2. The hub must
/// still remove the answered item, or every hand-typed question stays
/// open after the user answers it.
#[test]
fn run_answer_removes_renumbered_hand_typed_item() {
    let mut hand_typed = make_item(1, "Deploy tonight?", &[]);
    hand_typed.asked = None;
    let mut test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: vec![hand_typed.clone()],
        ..CardNote::default()
    });
    let renumbered = OpenItem {
        number: 2,
        ..hand_typed
    };
    test_tools.cards.notes_after_write.insert(
        "DEMO-KB-007".to_owned(),
        CardNote {
            stage: Some(Stage::Active),
            open_questions: vec![renumbered],
            ..CardNote::default()
        },
    );

    let outcome = run_answer(&test_tools.tools(), &make_demo_key(), 1, "A").unwrap();

    assert_eq!(
        outcome.lines,
        ["DEMO-KB-007 Q1 answered 'Deploy tonight?': A"]
    );
    assert_eq!(
        *test_tools.cards.writes.borrow(),
        [
            "add DEMO-KB-007 Decisions: Q1: Deploy tonight?\n  Answer: A",
            "remove DEMO-KB-007 Q2",
        ]
    );
}

/// Two numbered items can hold the same text. Their numbers never
/// shift, so the hub must still remove the one the user answered.
#[test]
fn run_answer_removes_numbered_duplicate_by_number() {
    let items = vec![
        make_item(2, "Deploy tonight?", &[]),
        make_item(4, "Deploy tonight?", &[]),
    ];
    let test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: items,
        ..CardNote::default()
    });

    run_answer(&test_tools.tools(), &make_demo_key(), 4, "A").unwrap();

    assert_eq!(
        test_tools.cards.writes.borrow().last().map(String::as_str),
        Some("remove DEMO-KB-007 Q4")
    );
}

/// Two equal hand-typed items both shift after the answer, so the hub
/// cannot tell which one was answered and must remove neither.
#[test]
fn run_answer_keeps_equal_hand_typed_items() {
    let mut first = make_item(1, "Deploy tonight?", &[]);
    first.asked = None;
    let second = OpenItem {
        number: 2,
        ..first.clone()
    };
    let mut test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: vec![first.clone(), second.clone()],
        ..CardNote::default()
    });
    test_tools.cards.notes_after_write.insert(
        "DEMO-KB-007".to_owned(),
        CardNote {
            stage: Some(Stage::Active),
            open_questions: vec![
                OpenItem { number: 2, ..first },
                OpenItem {
                    number: 3,
                    ..second
                },
            ],
            ..CardNote::default()
        },
    );

    let error = run_answer(&test_tools.tools(), &make_demo_key(), 1, "A").unwrap_err();

    assert!(matches!(error, HubError::PartlyDone { .. }));
    assert_eq!(
        *test_tools.cards.writes.borrow(),
        ["add DEMO-KB-007 Decisions: Q1: Deploy tonight?\n  Answer: A"]
    );
}

/// A mistyped or already answered number must not record a decision
/// for a question that is not open.
#[test]
fn run_answer_refuses_number_with_no_question() {
    let test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: vec![make_item(1, "Is the cache needed?", &[])],
        ..CardNote::default()
    });

    let error = run_answer(&test_tools.tools(), &make_demo_key(), 4, "A").unwrap_err();

    let HubError::NotDone(message) = error else {
        panic!("expected NotDone, got {error:?}");
    };
    assert_eq!(message, "DEMO-KB-007 has no open question Q4");
    assert!(test_tools.cards.writes.borrow().is_empty());
}

/// A line break in the answer lets `card` read the rest as an entry or
/// Log line of its own, such as an open question nobody asked, and an
/// empty answer records no decision. Both are refused before any write.
#[test]
fn run_answer_refuses_empty_or_multiline_answer() {
    let cases = [("empty", " "), ("newline", "A\n- Q9: injected?")];
    for (name, answer) in cases {
        let test_tools = make_tools_with_card(CardNote {
            open_questions: vec![make_item(1, "Deploy tonight?", &[])],
            ..CardNote::default()
        });

        let error = run_answer(&test_tools.tools(), &make_demo_key(), 1, answer).unwrap_err();

        let HubError::NotDone(message) = error else {
            panic!("{name}: expected NotDone, got {error:?}");
        };
        assert_eq!(message, "the answer must be one line of text", "{name}");
        assert!(test_tools.cards.writes.borrow().is_empty(), "{name}");
    }
}

/// Doubles with card `DEMO-KB-007` in active, holding card numbers Q1
/// and Q3, after `hub waiting` gave them question numbers Q1 and Q2.
fn make_tools_after_waiting() -> TestTools {
    let mut test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: vec![
            make_item(1, "Is the cache needed?", &["- A. Yes.", "- B. No."]),
            make_item(3, "Deploy tonight?", &["- A. Now.", "- B. Wait."]),
        ],
        ..CardNote::default()
    });
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Active);
    run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();
    test_tools
}

/// The user replies `Q2A` with the number `hub waiting` showed, not
/// the card's own Q3, so the answer must land on the card's Q3. The
/// echo names the question and the whole choice, so the user sees at
/// once when a reply hit the wrong question.
#[test]
fn run_answer_number_records_and_echoes() {
    let test_tools = make_tools_after_waiting();

    let outcome = run_answer_number(&test_tools.tools(), 2, "A", &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines,
        ["Q2 (DEMO-KB-007) Deploy tonight? -> A: Now."]
    );
    assert_eq!(
        test_tools.cards.writes.borrow().last().unwrap(),
        "remove DEMO-KB-007 Q3"
    );
}

/// Q numbers and P numbers are kept in separate files. If `hub picks`
/// wrote into the Q file, the user's `Q1A` would answer the pick.
#[test]
fn run_answer_number_ignores_pick_numbers() {
    let mut test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: vec![
            make_item(1, "Is the cache needed?", &["- A. Yes.", "- B. No."]),
            make_item(
                3,
                "Deploy tonight?",
                &["Pick: A", "- A. Now.", "- B. Wait."],
            ),
        ],
        ..CardNote::default()
    });
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Active);
    run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();
    run_picks(&test_tools.tools()).unwrap();

    let outcome = run_answer_number(&test_tools.tools(), 1, "A", &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines,
        ["Q1 (DEMO-KB-007) Is the cache needed? -> A: Yes."]
    );
    assert_eq!(
        test_tools.cards.writes.borrow().last().unwrap(),
        "remove DEMO-KB-007 Q1"
    );
}

/// A held pick waits under a Q number, so the user answers it by that
/// number. The echo tells the hub when the answer differs from the
/// choice the work went on with.
#[test]
fn run_answer_number_compares_answer_to_pick() {
    let mut test_tools = make_tools_after_waiting();
    let note = test_tools.cards.card_notes.get_mut("DEMO-KB-007").unwrap();
    let held_pick = ["Held: data-shape", "Pick: A"].map(str::to_owned);
    note.open_questions[1].lines.splice(0..0, held_pick);

    let outcome = run_answer_number(&test_tools.tools(), 2, "B", &make_time_1830()).unwrap();

    assert_eq!(
        outcome.lines,
        ["Q2 (DEMO-KB-007) Deploy tonight? -> B: Wait. (differs from the pick, A)"]
    );
}

/// Workers end a choice's label with `.`, `:` or `)`, as in `- B.`,
/// `- B:` or `- B)`. The echo must give the chosen text after each
/// form's label, or the user cannot see which choice the reply saved.
#[test]
fn run_answer_number_echoes_each_separator_form() {
    let mut test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: vec![
            make_item(1, "Dot choices?", &["- A. Memory.", "- B. Disk."]),
            make_item(2, "Colon choices?", &["- A: Memory.", "- B: Disk."]),
            make_item(3, "Paren choices?", &["- A) Memory.", "- B) Disk."]),
        ],
        ..CardNote::default()
    });
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Active);
    run_waiting(&test_tools.tools(), &make_time_1830()).unwrap();

    let echoes: Vec<String> = [1, 2, 3]
        .into_iter()
        .map(|number| {
            run_answer_number(&test_tools.tools(), number, "B", &make_time_1830())
                .unwrap()
                .lines
                .join("\n")
        })
        .collect();

    assert_eq!(
        echoes,
        [
            "Q1 (DEMO-KB-007) Dot choices? -> B: Disk.",
            "Q2 (DEMO-KB-007) Colon choices? -> B: Disk.",
            "Q3 (DEMO-KB-007) Paren choices? -> B: Disk.",
        ]
    );
}

/// A hand edit can change a question after the user saw it. Recording
/// the reply then would answer text the user never read, so nothing
/// is written.
#[test]
fn run_answer_number_refuses_changed_question() {
    let mut test_tools = make_tools_after_waiting();
    let note = test_tools.cards.card_notes.get_mut("DEMO-KB-007").unwrap();
    note.open_questions[1].text = "Deploy next week?".to_owned();

    let result = run_answer_number(&test_tools.tools(), 2, "A", &make_time_1830());

    assert!(matches!(result, Err(HubError::NotDone(_))));
    assert!(test_tools.cards.writes.borrow().is_empty());
}

/// A typo or a number from an old batch must not answer some other
/// question, so a number no question holds writes nothing.
#[test]
fn run_answer_number_refuses_unknown_number() {
    let test_tools = make_tools_after_waiting();

    let result = run_answer_number(&test_tools.tools(), 7, "A", &make_time_1830());

    assert!(matches!(result, Err(HubError::NotDone(_))));
    assert!(test_tools.cards.writes.borrow().is_empty());
}

/// Doubles with card `DEMO-KB-007` in active, whose open question Q3
/// has the given `Pick:` lines above its choices, after `hub picks`
/// gave it P1.
fn make_tools_after_picks(head: &[&str]) -> TestTools {
    let lines: Vec<&str> = head
        .iter()
        .copied()
        .chain(["- A. Now.", "- B. Wait."])
        .collect();
    let mut test_tools = make_tools_with_card(CardNote {
        stage: Some(Stage::Active),
        open_questions: vec![make_item(3, "Deploy tonight?", &lines)],
        ..CardNote::default()
    });
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-007".to_owned(), Stage::Active);
    run_picks(&test_tools.tools()).unwrap();
    test_tools
}

/// The user's answer to a pick is recorded on the card's own Q3. The
/// echo says whether the work already follows the answer, so the hub
/// knows whether to change it. An answer that is not a bare label is
/// not compared, so the echo only names the pick. The pick is the first
/// `Pick:` line, which a change puts on top.
#[test]
fn run_answer_pick_records_and_echoes() {
    let cases = [
        (
            "same",
            "B",
            "P1 (DEMO-KB-007) Deploy tonight? -> B: Wait. (same as the pick)",
        ),
        (
            "no-choice",
            "wait a week",
            "P1 (DEMO-KB-007) Deploy tonight? -> wait a week (the pick was B)",
        ),
    ];
    for (name, answer, expected) in cases {
        let test_tools = make_tools_after_picks(&["Pick: B", "Pick: A"]);

        let outcome = run_answer_pick(&test_tools.tools(), 1, answer).unwrap();

        assert_eq!(outcome.lines, [expected], "{name}");
        assert_eq!(
            test_tools.cards.writes.borrow().last().unwrap(),
            "remove DEMO-KB-007 Q3",
            "{name}"
        );
    }
}

/// Doubles with one idle session, `docs-fix`, and no card.
fn make_tools_with_session() -> TestTools {
    let mut test_tools = TestTools::new();
    test_tools
        .herdr
        .agents
        .push(make_agent("docs-fix", AgentStatus::Idle));
    test_tools
}

/// A question no card can hold was only said in chat, so a hub
/// handoff lost it. The record must keep the whole file, and the
/// printed ID is the one `hub answer --wait` takes.
#[test]
fn run_ask_session_saves_and_prints_id() {
    let test_tools = make_tools_with_session();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();

    let outcome = run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap();

    assert_eq!(
        outcome.lines,
        ["docs-fix asks 'Deploy tonight?' (wait sq:1)"]
    );
    let waits = read_saved_waits(test_tools.state_folder());
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0]["id"], "sq:1");
    assert_eq!(waits[0]["kind"], "question");
    assert_eq!(waits[0]["question"], QUESTION);
}

/// A saved question with no choices gives the user nothing to pick
/// in `hub waiting`. `hub ask --session` must name what is missing
/// and save no wait, as `hub ask` does for a card.
#[test]
fn run_ask_session_refuses_incomplete_question() {
    let test_tools = make_tools_with_session();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    let text = "## Deploy?\nDeploy now?\n";

    let error = run_ask_session(&test_tools.tools(), &name, text, None, &now).unwrap_err();

    let HubError::NotDone(message) = error else {
        panic!("expected NotDone, got {error:?}");
    };
    assert_eq!(
        message,
        "question lacks choices or a recommendation: fewer than 2 choices, \
         no Recommended: line, no If no reply: line"
    );
    assert!(read_saved_waits(test_tools.state_folder()).is_empty());
}

/// A rerun after a timeout or a handoff asks the same question again.
/// A second copy would stay listed after the user answers the first,
/// so the user would be asked twice.
#[test]
fn run_ask_session_refuses_same_open_question() {
    let test_tools = make_tools_with_session();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap();

    let error = run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap_err();

    let HubError::NotDone(message) = error else {
        panic!("expected NotDone, got {error:?}");
    };
    assert_eq!(message, "docs-fix already asks 'Deploy tonight?' as sq:1");
    assert_eq!(read_saved_waits(test_tools.state_folder()).len(), 1);
}

/// The answer is a decision the user made. The wait log must hold it
/// once the record is gone, or the decision goes with the wait.
#[test]
fn run_answer_wait_logs_then_ends_wait() {
    let test_tools = make_tools_with_session();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap();

    let answer = WaitReply::Answer("A".to_owned());
    let outcome = run_answer_wait(&test_tools.tools(), "sq:1", answer, &now).unwrap();

    assert_eq!(outcome.lines, ["sq:1 (docs-fix) Deploy tonight? -> A"]);
    assert!(read_saved_waits(test_tools.state_folder()).is_empty());
    let log = read_wait_log(test_tools.state_folder());
    assert_eq!(log.len(), 2);
    assert_eq!(log[1]["event"], "answered");
    assert_eq!(log[1]["answer"], "A");
}

/// The wait log is the only place that keeps an answer. When the log
/// cannot be written the wait must stay saved, or the question goes
/// away with no record of what the user decided.
#[test]
fn run_answer_wait_keeps_unlogged_wait() {
    let test_tools = make_tools_with_session();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap();
    // A folder in the log's place makes the next log line fail.
    let log = test_tools
        .state_folder()
        .join("hub/session-waits-log.jsonl");
    fs::remove_file(&log).unwrap();
    fs::create_dir(&log).unwrap();

    let answer = WaitReply::Answer("A".to_owned());
    let result = run_answer_wait(&test_tools.tools(), "sq:1", answer, &now);

    assert!(matches!(result, Err(HubError::File { .. })));
    assert_eq!(read_saved_waits(test_tools.state_folder()).len(), 1);
}

/// A session can close before the user answers its question. The
/// answer must still be recorded and the wait ended, or the question
/// stays in `hub waiting` with no way to end it.
#[test]
fn run_answer_wait_ends_gone_sessions_question() {
    let mut test_tools = make_tools_with_session();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap();
    // The session's tab closes, so Herdr no longer has the agent.
    test_tools.herdr.agents.clear();

    let answer = WaitReply::Answer("A".to_owned());
    run_answer_wait(&test_tools.tools(), "sq:1", answer, &now).unwrap();

    assert!(read_saved_waits(test_tools.state_folder()).is_empty());
    let log = read_wait_log(test_tools.state_folder());
    assert_eq!(log[1]["event"], "answered");
}

/// `hub answer --wait` takes any wait ID the user types. A flag's ID
/// must end nothing, or the flag is logged as answered and its "needs
/// you" mark stays with no wait behind it.
#[test]
fn run_answer_wait_refuses_a_flag_id() {
    let test_tools = make_tools_with_session();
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

    let answer = WaitReply::Answer("A".to_owned());
    let result = run_answer_wait(&test_tools.tools(), "flag:docs-fix", answer, &now);

    assert!(matches!(result, Err(HubError::NotDone(_))));
    assert_eq!(read_saved_waits(test_tools.state_folder()).len(), 1);
}

/// The echo prints the reply on one line, and an empty answer decides
/// nothing. Either must end no wait, or the question leaves
/// `hub waiting` with no usable answer in the log.
#[test]
fn run_answer_wait_refuses_unusable_reply() {
    let cases = [
        ("blank", WaitReply::Answer(" ".to_owned())),
        ("line-break", WaitReply::Answer("A\nand B".to_owned())),
        ("blank-drop", WaitReply::Drop(String::new())),
    ];
    for (case, reply) in cases {
        let test_tools = make_tools_with_session();
        let name: AgentName = "docs-fix".parse().unwrap();
        let now = make_time_1830();
        run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap();

        let result = run_answer_wait(&test_tools.tools(), "sq:1", reply, &now);

        assert!(matches!(result, Err(HubError::NotDone(_))), "{case}");
        assert_eq!(
            read_saved_waits(test_tools.state_folder()).len(),
            1,
            "{case}"
        );
    }
}

/// A dropped question was never answered. The wait log must say so
/// with the reason, or a later reader takes the reason for the user's
/// answer.
#[test]
fn run_answer_wait_logs_drop_as_dropped() {
    let test_tools = make_tools_with_session();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap();

    let reason = WaitReply::Drop("no longer needed".to_owned());
    let outcome = run_answer_wait(&test_tools.tools(), "sq:1", reason, &now).unwrap();

    assert_eq!(
        outcome.lines,
        ["sq:1 (docs-fix) Deploy tonight? dropped: no longer needed"]
    );
    let log = read_wait_log(test_tools.state_folder());
    assert_eq!(log[1]["event"], "dropped");
    assert_eq!(log[1]["reason"], "no longer needed");
}

/// The user answers by the key `hub waiting` shows, such as `Q1A`.
/// For a session question the reply must reach the wait log and end
/// the wait, or the question shows again with its answer lost.
#[test]
fn run_answer_number_answers_a_session_question() {
    let test_tools = make_tools_with_session();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap();
    run_waiting(&test_tools.tools(), &now).unwrap();

    let outcome = run_answer_number(&test_tools.tools(), 1, "A", &now).unwrap();

    assert_eq!(
        outcome.lines,
        ["Q1 (docs-fix) Deploy tonight? -> A: Deploy from the branch."]
    );
    let log = read_wait_log(test_tools.state_folder());
    let last = log.last().unwrap();
    assert_eq!(last["event"], "answered");
    assert_eq!(last["answer"], "A");
    assert!(read_saved_waits(test_tools.state_folder()).is_empty());
}

/// Session question IDs start again at `sq:1` once the session waits
/// file is removed, which is the way out of a damaged one. A number
/// from an older message must not answer the new question that got
/// the same ID, since the user never saw it.
#[test]
fn run_answer_number_refuses_changed_session_question() {
    let test_tools = make_tools_with_session();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();
    run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap();
    run_waiting(&test_tools.tools(), &now).unwrap();
    // The next question gets `sq:1` again once the file is removed.
    fs::remove_file(test_tools.state_folder().join("hub/session-waits.json")).unwrap();
    let other_question = QUESTION.replace("Deploy tonight?", "Delete the old logs?");
    run_ask_session(&test_tools.tools(), &name, &other_question, None, &now).unwrap();

    let result = run_answer_number(&test_tools.tools(), 1, "A", &now);

    assert!(matches!(result, Err(HubError::NotDone(_))));
    assert_eq!(read_saved_waits(test_tools.state_folder()).len(), 1);
}
