//! Tests of `hub answer`.

use std::fs;

use hub::decisions::asking::{
    WaitReply, run_answer, run_answer_number, run_answer_pick, run_answer_wait, run_ask_session,
};
use hub::decisions::pick_list::run_picks;
use hub::decisions::waiting_list::run_waiting;
use hub::external::cards::{CardNote, OpenItem, Stage};
use hub::layout::needs_you::run_flag;
use hub::shared::{AgentName, HubError};

use crate::commands::decisions::{
    make_demo_key, make_item, make_tools_with_card, make_tools_with_session,
};
use crate::common::{QUESTION, TestTools, make_time_1830, read_saved_waits, read_wait_log};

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

    let outcome = run_answer(
        &test_tools.tools(),
        &make_demo_key(),
        3,
        "A",
        &make_time_1830(),
    )
    .unwrap();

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

    let error = run_answer(
        &test_tools.tools(),
        &make_demo_key(),
        3,
        "A",
        &make_time_1830(),
    )
    .unwrap_err();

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

    let error = run_answer(
        &test_tools.tools(),
        &make_demo_key(),
        3,
        "A",
        &make_time_1830(),
    )
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        "added the answer to DEMO-KB-007 Decisions, but card: vault not mounted"
    );
    assert_eq!(
        *test_tools.cards.writes.borrow(),
        ["add DEMO-KB-007 Decisions: Q3 asked 2026-11-24: Deploy tonight?\n  Answer: A"]
    );
}

/// `hub gate promote` holds a card until its worker reports after the
/// user's answer, so the answer's time must reach the gate record, even
/// when the removal fails after the answer is on the card.
#[test]
fn run_answer_saves_answer_time_in_record() {
    for remove_error in [None, Some("card: vault not mounted")] {
        let mut test_tools = make_tools_with_card(CardNote {
            stage: Some(Stage::Active),
            open_questions: vec![make_item(3, "Deploy tonight?", &[])],
            ..CardNote::default()
        });
        test_tools.cards.remove_error = remove_error.map(str::to_owned);
        let gates = test_tools.state_folder().join("hub/gates");
        fs::create_dir_all(&gates).unwrap();
        let record_path = gates.join("DEMO-KB-007.json");
        fs::write(&record_path, r#"{"workers": ["demo-kb-007-fix"]}"#).unwrap();

        let _ = run_answer(
            &test_tools.tools(),
            &make_demo_key(),
            3,
            "A",
            &make_time_1830(),
        );

        let text = fs::read_to_string(&record_path).unwrap();
        let record: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            record["answered_at"], "2026-12-14T18:30:00Z",
            "{remove_error:?}"
        );
        assert_eq!(record["workers"][0], "demo-kb-007-fix");
    }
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

    let error = run_answer(
        &test_tools.tools(),
        &make_demo_key(),
        3,
        "A",
        &make_time_1830(),
    )
    .unwrap_err();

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

    let outcome = run_answer(
        &test_tools.tools(),
        &make_demo_key(),
        1,
        "A",
        &make_time_1830(),
    )
    .unwrap();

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

    run_answer(
        &test_tools.tools(),
        &make_demo_key(),
        4,
        "A",
        &make_time_1830(),
    )
    .unwrap();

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

    let error = run_answer(
        &test_tools.tools(),
        &make_demo_key(),
        1,
        "A",
        &make_time_1830(),
    )
    .unwrap_err();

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

    let error = run_answer(
        &test_tools.tools(),
        &make_demo_key(),
        4,
        "A",
        &make_time_1830(),
    )
    .unwrap_err();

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

        let error = run_answer(
            &test_tools.tools(),
            &make_demo_key(),
            1,
            answer,
            &make_time_1830(),
        )
        .unwrap_err();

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

        let outcome = run_answer_pick(&test_tools.tools(), 1, answer, &make_time_1830()).unwrap();

        assert_eq!(outcome.lines, [expected], "{name}");
        assert_eq!(
            test_tools.cards.writes.borrow().last().unwrap(),
            "remove DEMO-KB-007 Q3",
            "{name}"
        );
    }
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
