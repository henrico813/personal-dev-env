//! Tests of `hub ask`.

use std::ffi::OsString;
use std::fs;
use std::process::Command;

use hub::decisions::asking::{
    AskMode, WaitReason, WaitReply, run_answer_wait, run_ask, run_ask_session,
};
use hub::external::cards::{CardNote, Stage};
use hub::external::herdr::AgentStatus;
use hub::shared::{AgentName, HubError};

use crate::commands::decisions::{
    make_demo_key, make_item, make_tools_with_card, make_tools_with_session,
};
use crate::commands::layout::make_tools_with_worker;
use crate::commands::{make_invocation, run_hub};
use crate::common::{
    QUESTION, TempFolder, TestTools, make_agent, make_time_1830, read_saved_waits,
};

/// `hub ask --session` saves `HUB_RUN`, the run folder of the hub
/// that asks, with the question. Without it the saved wait no longer
/// names the run that asked.
#[test]
fn ask_session_saves_hub_run_with_question() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
    let question = test_tools.path().join("question.md");
    fs::write(&question, QUESTION).unwrap();
    let run = test_tools.run_path();
    let mut invocation = make_invocation(&test_tools);
    invocation.hub_run = Some(OsString::from(&run));
    let args = ["ask", "--session", "docs-fix", question.to_str().unwrap()];

    run_hub(&invocation, &args).unwrap();

    let waits = read_saved_waits(test_tools.state_folder());
    assert_eq!(waits.len(), 1, "{waits:?}");
    assert_eq!(waits[0]["run"], run.to_str().unwrap());
}

/// `hub ask --wait merge` holds the question while the user is away,
/// with a `Held: merge` line and no pick. Without it a merge question
/// becomes a pick, and the merge goes on without the user's word.
#[test]
fn ask_wait_holds_question_while_user_away() {
    let mut test_tools = TestTools::new();
    let card = CardNote {
        stage: Some(Stage::Active),
        ..CardNote::default()
    };
    test_tools
        .cards
        .card_notes
        .insert("DEMO-KB-007".to_owned(), card);
    test_tools.save_away_sample("away.json");
    let question = test_tools.path().join("question.md");
    fs::write(&question, QUESTION).unwrap();
    let invocation = make_invocation(&test_tools);
    let file = question.to_str().unwrap();
    let args = ["ask", "--wait", "merge", "DEMO-KB-007", file];

    run_hub(&invocation, &args).unwrap();

    let writes = test_tools.cards.writes.borrow();
    assert!(
        writes[0].contains("Deploy tonight?\n  Held: merge\n"),
        "{writes:?}"
    );
    assert!(!writes[0].contains("Pick:"), "{writes:?}");
}

/// `hub ask` files a plain question unless `--pick` is set. While the
/// user is here and no auto run covers the card, a pick is refused with
/// exit code 3. Swapped flags would refuse every plain question, or
/// file a worker's forced pick as a plain question.
#[test]
fn ask_flags_choose_pick_or_plain_question() {
    let cases: [(&[&str], Option<u8>); 2] = [(&[], None), (&["--pick"], Some(3))];
    for (flags, expected_exit_code) in cases {
        let mut test_tools = TestTools::new();
        let card = CardNote {
            stage: Some(Stage::Active),
            ..CardNote::default()
        };
        test_tools
            .cards
            .card_notes
            .insert("DEMO-KB-007".to_owned(), card);
        let question = test_tools.path().join("question.md");
        fs::write(&question, QUESTION).unwrap();
        let invocation = make_invocation(&test_tools);
        let mut args = vec!["ask"];
        args.extend(flags);
        args.extend(["DEMO-KB-007", question.to_str().unwrap()]);

        let asked = run_hub(&invocation, &args);

        let exit_code = asked.as_ref().err().map(|error| error.exit_code());
        assert_eq!(exit_code, expected_exit_code, "{flags:?}: {asked:?}");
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

/// A session's question is a wait, so its pane shows the mark at
/// once, and the answer ends the wait and clears the mark. Without
/// the sync, each would wait for the watcher, which syncs each minute.
#[test]
fn run_ask_session_marks_pane_until_answered() {
    let mut test_tools = make_tools_with_worker();
    let name: AgentName = "docs-fix".parse().unwrap();
    let now = make_time_1830();

    run_ask_session(&test_tools.tools(), &name, QUESTION, None, &now).unwrap();

    assert_eq!(test_tools.herdr.marks.borrow().len(), 1);
    assert_eq!(test_tools.herdr.marks.borrow()[0].0, "w4:p2");
    // The fake Herdr does not show a mark it was asked to set.
    test_tools.herdr.agents[0].marked = true;
    let id = read_saved_waits(test_tools.state_folder())[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let answer = WaitReply::Answer("A".to_owned());

    run_answer_wait(&test_tools.tools(), &id, answer, &now).unwrap();

    assert_eq!(*test_tools.herdr.cleared.borrow(), ["w4:p2"]);
}

/// The `hub start` handoff tells workers to pass these six reasons to
/// `hub ask --wait`. A reason that fails to parse exits 2 and files
/// nothing, so a high-risk question would never reach the card. Each
/// one here gets past the parser and stops at the missing file.
#[test]
fn hub_ask_wait_accepts_handoff_reasons() {
    for reason in [
        "merge",
        "approval",
        "delete",
        "secret",
        "data-shape",
        "rule",
    ] {
        let folder = TempFolder::new();
        let output = Command::new(env!("CARGO_BIN_EXE_hub"))
            .args(["ask", "--wait", reason, "DEMO-1", "missing.md"])
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", folder.path().display()))
            .env("HOME", folder.path())
            .env("HERDR_SOCKET_PATH", folder.path().join("herdr.sock"))
            .output()
            .unwrap();

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_ne!(output.status.code(), Some(2), "{reason}: {stderr}");
        assert!(stderr.contains("missing.md"), "{reason}: {stderr}");
    }
}
