mod common;

use std::fs::{self, File};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use hub::commands::clean::run_clean;
use hub::commands::next::{NextOptions, run_next};
use hub::commands::send::{SendRequest, run_send};
use hub::external::cards::{CardBoardCounts, CardNote, Stage};
use hub::external::herdr::{Agent, AgentKind, AgentStatus, HerdrCode, Pane};
use hub::watch::wait::{WaitRequest, run_wait};
use serde_json::{Value, json};

use common::{
    OpenCodeRow, TestTools, approve_rules, make_agent, make_opencode_session, make_refusal,
    make_time, read_events, write_opencode_db, write_opencode_session,
};

/// Runs one `run_next` check and returns its line.
fn check_once(test_tools: &TestTools) -> String {
    run_one_check(test_tools, false)
}

/// Runs one `run_next` check that also starts reviews, and returns
/// its line.
fn check_once_starting_reviews(test_tools: &TestTools) -> String {
    run_one_check(test_tools, true)
}

/// Runs one check, with `--start-reviews` when `start_reviews` is set.
fn run_one_check(test_tools: &TestTools, start_reviews: bool) -> String {
    let options = NextOptions {
        timeout: Some(Duration::ZERO),
        poll: Duration::ZERO,
        json: false,
        process_id: 1,
        cwd: test_tools.path().to_owned(),
        start_reviews,
    };
    let outcome = run_next(&test_tools.tools(), &test_tools.run(), &options).unwrap();
    outcome.lines.join("\n")
}

/// Writes `report-NAME.md` with a modification time a minute ago, old
/// enough for `run_next` to announce it.
fn write_old_report(test_tools: &TestTools, name: &str) {
    let path = test_tools.run_path().join(format!("report-{name}.md"));
    fs::write(&path, "PR opened.\n").unwrap();
    let a_minute_ago = SystemTime::now() - Duration::from_secs(60);
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(a_minute_ago)
        .unwrap();
}

/// Deletes `.minute-pass.json`, so the next check runs the minute pass
/// at once instead of a minute later.
fn forget_minute_pass(test_tools: &TestTools) {
    fs::remove_file(test_tools.run_path().join(".minute-pass.json")).unwrap();
}

/// Adds an idle worker whose report was read, on a card at `stage`,
/// working from a folder outside any repository, so git finds nothing
/// unsaved.
fn add_finished_worker(test_tools: &mut TestTools, name: &str, key: &str, stage: Stage) {
    let folder = test_tools.path().to_owned();
    test_tools.herdr.agents.push(Agent {
        session_id: Some(format!("ses_{name}")),
        folders: vec![folder],
        ..make_agent(name, AgentStatus::Idle)
    });
    test_tools.cards.stages.insert(key.to_owned(), stage);
    test_tools
        .cards
        .card_notes
        .insert(key.to_owned(), CardNote::default());
    let archive = format!("report-{name}.2214.read");
    fs::write(test_tools.run_path().join(archive), "PR opened.\n").unwrap();
}

/// Makes the hub's own pane `w1:kanban-hub` hold session `ses_hub`,
/// whose last step read `tokens` of context.
fn set_hub_context(test_tools: &mut TestTools, tokens: u64) {
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_hub".to_owned()),
        ..make_agent("kanban-hub", AgentStatus::Working)
    });
    test_tools.own_pane = Some("w1:kanban-hub".to_owned());
    let step = OpenCodeRow {
        session: "ses_hub",
        kind: "assistant",
        updated_ms: 0,
        data: json!({"tokens": {"input": tokens, "cache": {"read": 0, "write": 0}}}),
    };
    write_opencode_db(&test_tools.build_opencode_path(), &[step]);
}

/// Makes this hub `kanban-hub-2`, in pane `w1:kanban-hub-2`, with a
/// `rules.md` model at medium effort and a `handoff` event from the old
/// hub `kanban-hub-1` whose review is due. Returns the review file.
fn add_due_review(test_tools: &mut TestTools) -> PathBuf {
    test_tools
        .herdr
        .agents
        .push(make_agent("kanban-hub-2", AgentStatus::Working));
    test_tools.own_pane = Some("w1:kanban-hub-2".to_owned());
    let run_path = test_tools.run_path();
    let model_rule = "- start hubs with `--model 'claude-code/claude-opus-5-5#medium'`.";
    fs::write(run_path.join("rules.md"), format!("{model_rule}\n")).unwrap();
    approve_rules(&run_path, &[model_rule]);
    let review = test_tools
        .state_folder()
        .join("handoffs/20261111-kanban-hub-1-review.md");
    let handoff = json!({
        "at": "2026-11-11T22:14:00Z",
        "event": "handoff",
        "old": "kanban-hub-1",
        "old_session": "ses_kanban-hub-1",
        "tab": "w1:t-kanban-hub-1",
        "new": "kanban-hub-2",
        "review": review,
    });
    fs::write(run_path.join("events.jsonl"), format!("{handoff}\n")).unwrap();
    review
}

/// The hub runs `run_read` and a new `run_next` in one reply, so a
/// report line must be recorded when it prints. Wiring that prints it
/// but never records it wakes the hub for the same report on every
/// restart.
#[test]
fn run_next_records_report_it_prints() {
    let test_tools = TestTools::new();
    write_old_report(&test_tools, "docs-fix");

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "report docs-fix (hub -)");
    assert_eq!(second, "timeout (hub -)");
    let events = read_events(&test_tools.run_path());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "announced");
    assert_eq!(events[0]["name"], "docs-fix");
}

/// A report the watch found missed tells the hub that no `run_next`
/// ran for 10 minutes. It prints once as `missed report`, in place of
/// the plain report line, and counts as announced, so the hub is not
/// woken twice for it.
#[test]
fn run_next_prints_missed_report_once() {
    let test_tools = TestTools::new();
    write_old_report(&test_tools, "docs-fix");
    let report = test_tools.run_path().join("report-docs-fix.md");
    let modified = fs::metadata(&report).unwrap().modified().unwrap();
    let mtime_ns = modified
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let missed = json!({"at": "2026-11-12T08:12:00Z", "event": "report_missed",
        "name": "docs-fix", "mtime_ns": u64::try_from(mtime_ns).unwrap()});
    fs::write(
        test_tools.run_path().join("events.jsonl"),
        format!("{missed}\n"),
    )
    .unwrap();

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "missed report docs-fix (hub -)");
    assert_eq!(second, "timeout (hub -)");
}

/// A worker that stays idle after the watch's one prod still owes its
/// report, and only the hub can decide what to do. It hears of the
/// prod once, since a line at every check would wake it every 5
/// seconds.
#[test]
fn run_next_prints_unanswered_prod_once() {
    let test_tools = TestTools::new();
    let unanswered = json!({"at": "2026-11-12T08:30:00Z", "event": "prod_unanswered",
        "name": "docs-fix", "since": "2026-11-12T08:00:00Z"});
    fs::write(
        test_tools.run_path().join("events.jsonl"),
        format!("{unanswered}\n"),
    )
    .unwrap();

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "no report from docs-fix after a prod (hub -)");
    assert_eq!(second, "timeout (hub -)");
}

/// A worker that ignores a second prod, for a later report it owes,
/// must wake the hub again. Otherwise the hub never learns that the
/// worker sat idle a second time.
#[test]
fn run_next_prints_later_prod_again() {
    let test_tools = TestTools::new();
    let events = test_tools.run_path().join("events.jsonl");
    let earlier = json!({"at": "2026-11-12T08:30:00Z", "event": "prod_unanswered",
        "name": "docs-fix", "since": "2026-11-12T08:00:00Z"});
    fs::write(&events, format!("{earlier}\n")).unwrap();
    // The hub hears of the first prod here.
    check_once(&test_tools);
    let later = json!({"at": "2026-11-12T09:30:00Z", "event": "prod_unanswered",
        "name": "docs-fix", "since": "2026-11-12T09:00:00Z"});
    fs::write(&events, format!("{earlier}\n{later}\n")).unwrap();

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "no report from docs-fix after a prod (hub -)");
    assert_eq!(second, "timeout (hub -)");
}

/// A worker that reports after the watch logged its unanswered prod
/// has answered it. Telling the hub "no report" then would be false
/// and could make it chase a worker that already finished.
#[test]
fn run_next_skips_prod_answered_by_report() {
    let test_tools = TestTools::new();
    let unanswered = json!({"at": "2026-11-12T08:30:00Z", "event": "prod_unanswered",
        "name": "docs-fix", "since": "2026-11-12T08:00:00Z"});
    fs::write(
        test_tools.run_path().join("events.jsonl"),
        format!("{unanswered}\n"),
    )
    .unwrap();
    write_old_report(&test_tools, "docs-fix");

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "report docs-fix (hub -)");
    assert_eq!(second, "timeout (hub -)");
}

/// A report from before the owed time does not answer the prod. A
/// worker that reported, got new work and then ignored the prod still
/// owes a report, and the hub must hear of it.
#[test]
fn run_next_prints_prod_after_older_report() {
    let test_tools = TestTools::new();
    write_old_report(&test_tools, "docs-fix");
    // The hub has read the old report, so only the prod is news.
    fs::rename(
        test_tools.run_path().join("report-docs-fix.md"),
        test_tools.run_path().join("report-docs-fix.0750.read"),
    )
    .unwrap();
    let since = jiff::Timestamp::now();
    let unanswered = json!({"at": since.to_string(), "event": "prod_unanswered",
        "name": "docs-fix", "since": since.to_string()});
    fs::write(
        test_tools.run_path().join("events.jsonl"),
        format!("{unanswered}\n"),
    )
    .unwrap();

    let first = check_once(&test_tools);

    assert_eq!(first, "no report from docs-fix after a prod (hub -)");
}

/// A session that stays blocked must wake the hub once, not every 5
/// seconds, and must wake it again when it blocks a second time.
#[test]
fn run_next_prints_each_blocked_state_once() {
    let mut test_tools = TestTools::new();
    let make_blocked_agent = |state_seq| Agent {
        state_seq,
        ..make_agent("demo-kb-009-auto", AgentStatus::Blocked)
    };
    test_tools.herdr.agents = vec![make_blocked_agent(4)];

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);
    test_tools.herdr.agents = vec![make_blocked_agent(6)];
    let third = check_once(&test_tools);

    assert_eq!(first, "blocked demo-kb-009-auto (hub -)");
    assert_eq!(second, "timeout (hub -)");
    assert_eq!(third, "blocked demo-kb-009-auto (hub -)");
}

/// The hub must hear "hand off now" once it reaches 150k, and only
/// once, or it either runs out of context or is told on every wake.
#[test]
fn run_next_tells_hub_hand_off_once() {
    let mut test_tools = TestTools::new();
    set_hub_context(&mut test_tools, 150_000);

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "hand off now: hub at 150k");
    assert_eq!(second, "timeout (hub 150k)");
}

/// A Pi hub must hear "hand off now" at 150k, and only once, so its
/// saved `hub_context_told` line must read back as the same Pi session.
/// The count includes the reply's output, which joins the next request,
/// so this hub is at the mark only with its 10 output tokens.
#[test]
fn run_next_tells_pi_hub_handoff_once() {
    let mut test_tools = TestTools::new();
    let session = test_tools.path().join("pi-hub.jsonl");
    let reply = r#"{"type":"message","id":"a1","parentId":null,"message":{"role":"assistant","usage":{"input":9990,"output":10,"cacheRead":130000,"cacheWrite":10000},"stopReason":"stop"}}"#;
    fs::write(&session, format!("{reply}\n")).unwrap();
    test_tools.herdr.agents.push(Agent {
        kind: AgentKind::Pi,
        session_id: Some(session.display().to_string()),
        ..make_agent("kanban-hub", AgentStatus::Working)
    });
    test_tools.own_pane = Some("w1:kanban-hub".to_owned());

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(first, "hand off now: hub at 150k");
    assert_eq!(second, "timeout (hub 150k)");
}

/// A hub told to hand off before `hub` saved programs has a
/// `hub_context_told` line with no program. It must still count for
/// that OpenCode hub, or every hub past 150k is told again after an
/// update.
#[test]
fn run_next_honors_told_line_without_program() {
    let mut test_tools = TestTools::new();
    set_hub_context(&mut test_tools, 150_000);
    let told = r#"{"at":"2026-11-11T22:00:00Z","event":"hub_context_told","session":"ses_hub"}"#;
    fs::write(
        test_tools.run_path().join("events.jsonl"),
        format!("{told}\n"),
    )
    .unwrap();

    let line = check_once(&test_tools);

    assert_eq!(line, "timeout (hub 150k)");
}

/// The `hub_context_told` line saves the hub's program beside its
/// session, so a later `hub` reads a Pi hub's line without guessing
/// from the ID.
#[test]
fn run_next_saves_program_with_told_session() {
    let mut test_tools = TestTools::new();
    set_hub_context(&mut test_tools, 150_000);

    check_once(&test_tools);

    let events = read_events(&test_tools.run_path());
    let told = events
        .iter()
        .find(|event| event["event"] == "hub_context_told")
        .unwrap();
    assert_eq!(told["session"], "ses_hub");
    assert_eq!(told["program"], "opencode");
}

/// `.recorded-hub.json` saves the hub's program beside its session, so
/// a later `hub` finds a Pi hub's record without guessing from the ID.
#[test]
fn run_next_records_hub_program() {
    let mut test_tools = TestTools::new();
    test_tools.own_session = Some(make_opencode_session("ses_hub"));

    check_once(&test_tools);

    let path = test_tools.run_path().join(".recorded-hub.json");
    let record: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(record["session_id"], "ses_hub");
    assert_eq!(record["program"], "opencode");
}

/// Herdr can drop the hub pane's name after the hub's OpenCode
/// restarts. The hub must still be told to hand off, and told how to
/// name its pane again, or it runs out of context with no warning.
#[test]
fn run_next_hands_off_unnamed_hub_pane() {
    let mut test_tools = TestTools::new();
    set_hub_context(&mut test_tools, 150_000);
    test_tools.herdr.agents[0].name = String::new();

    let line = check_once(&test_tools);

    assert_eq!(
        line,
        "hand off now: hub at 150k\n\
         hub pane has no name -> herdr agent rename w1:kanban-hub NAME"
    );
}

/// A crash can cut the log's last line short, and a newer hub can
/// write events this one does not know. Either must be skipped while
/// the lines after it still count, or `run_next` stops for the rest of
/// the run or announces a report again.
#[test]
fn run_next_reads_log_past_broken_lines() {
    let test_tools = TestTools::new();
    write_old_report(&test_tools, "docs-fix");
    check_once(&test_tools);
    let run_path = test_tools.run_path();
    let announced = fs::read_to_string(run_path.join("events.jsonl")).unwrap();
    let unknown = r#"{"at":"2026-11-11T03:14:03Z","event":"newer_kind","name":"docs-fix"}"#;
    let cut_off = r#"{"at":"2026-11-11T03:14:05Z","event":"anno"#;
    fs::write(
        run_path.join("events.jsonl"),
        format!("{unknown}\n{announced}{cut_off}"),
    )
    .unwrap();

    let line = check_once(&test_tools);

    assert_eq!(line, "timeout (hub -)");
}

/// A newer `run_next` can take over while an older one is still in its
/// check. The older one must then record nothing, or the newer one
/// never prints that report and the hub never reads it.
#[test]
fn run_next_records_nothing_once_superseded() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Blocked)];
    let request = SendRequest {
        name: "docs-fix".parse().unwrap(),
        machine: None,
        text: "Rebase on main.".to_owned(),
    };
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    run_send(&test_tools.tools(), &test_tools.run(), &request, &now).unwrap();
    test_tools.herdr.agents = vec![make_agent("docs-fix", AgentStatus::Idle)];
    write_old_report(&test_tools, "notes-fix");
    // A newer watcher claims the run folder while the held message is
    // typed.
    let claim = test_tools.run_path().join(".watcher-pid");
    test_tools.herdr.on_prompt = Some(Box::new(move || fs::write(&claim, "2\n").unwrap()));

    let replaced = check_once(&test_tools);
    let next_check = check_once(&test_tools);

    assert_eq!(replaced, "replaced by a newer hub next");
    assert_eq!(next_check, "report notes-fix (hub -)");
}

/// The hub must hear once when the `card board` counts go over their
/// limit, so it starts no new work, and again after they fell back and
/// rose again. Telling it on every check costs a hub turn each time,
/// and never telling it again lets the cards pile up a second time.
/// Counts already over their limit when the run starts are not a
/// crossing, so the first check stays quiet.
#[test]
fn run_next_wakes_once_per_board_crossing() {
    let mut test_tools = TestTools::new();
    // The review count alone passes its limit; a combined count once
    // hid this.
    let make_board_counts = |in_review| CardBoardCounts {
        active: 2,
        in_review,
        active_limit: 8,
        in_review_limit: 6,
    };
    test_tools.cards.board = Some(make_board_counts(9));

    let first = check_once(&test_tools);
    forget_minute_pass(&test_tools);
    let still_over = check_once(&test_tools);
    test_tools.cards.board = Some(make_board_counts(6));
    forget_minute_pass(&test_tools);
    let under = check_once(&test_tools);
    test_tools.cards.board = Some(make_board_counts(9));
    forget_minute_pass(&test_tools);
    let over_again = check_once(&test_tools);

    assert_eq!(first, "timeout (hub -)");
    assert_eq!(still_over, "timeout (hub -)");
    assert_eq!(under, "timeout (hub -)");
    assert_eq!(
        over_again,
        "board over its limit: active 2 of 8, in-review 9 of 6 (hub -)"
    );
}

/// The hub must hear once that a merge left a card open, with what
/// holds it, so it ticks what was checked or asks the user. Silence
/// leaves the card for the user to close by hand, and a line on every
/// check costs a hub turn each time. A later reason must print again,
/// since the card is still open.
#[test]
fn run_next_prints_each_merge_wait_once() {
    let mut test_tools = TestTools::new();
    let key = "DEMO-KB-007".to_owned();
    test_tools.cards.stages.insert(key.clone(), Stage::Active);
    let two_unticked = "2 unticked in Acceptance Criteria".to_owned();
    test_tools
        .cards
        .merge_waits
        .insert(key.clone(), two_unticked);

    let first = check_once(&test_tools);
    forget_minute_pass(&test_tools);
    let same_reason = check_once(&test_tools);
    let one_unticked = "1 unticked in Acceptance Criteria".to_owned();
    test_tools.cards.merge_waits.insert(key, one_unticked);
    forget_minute_pass(&test_tools);
    let new_reason = check_once(&test_tools);

    assert_eq!(
        first,
        "card open after merge DEMO-KB-007: 2 unticked in Acceptance Criteria (hub -)"
    );
    assert_eq!(same_reason, "timeout (hub -)");
    assert_eq!(
        new_reason,
        "card open after merge DEMO-KB-007: 1 unticked in Acceptance Criteria (hub -)"
    );
}

/// `run_next` must name finished sessions and leave them open, so the
/// hub decides when to run `run_clean`. A minute pass that closed them
/// itself once closed a worker that had moved to another card and asked
/// for a pull request approval, and the user waited on a request that
/// no longer existed.
#[test]
fn run_next_only_lists_finished_sessions() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(
        first,
        "to-close demo-kb-001-impl: DEMO-KB-001 done; run hub clean"
    );
    assert_eq!(
        second,
        "to-park demo-kb-007-impl: DEMO-KB-007 in-review; run hub clean"
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
    assert!(test_tools.cards.links.borrow().is_empty());
    assert!(!test_tools.state_folder().join("hub/parked").exists());
}

/// A worker that started a wait still has a job to finish, such as a
/// merge once CI passes. Listed `to-park`, a hub that trusts the line
/// parks it in the middle of that job.
#[test]
fn run_next_keeps_worker_waiting_on_job() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );
    let wait = WaitRequest {
        name: "demo-kb-007-impl".parse().unwrap(),
        pid: Some(std::process::id()),
        file: None,
        deadline_minutes: 30,
    };
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");
    run_wait(&test_tools.run(), &wait, &now).unwrap();

    let line = check_once(&test_tools);

    assert_eq!(line, "timeout (hub -)");
}

/// The hub must hear about a finished session once. Listing it again on
/// every minute pass costs the hub a turn each minute until it runs
/// `run_clean`. A session that leaves that state and comes back must be
/// listed again, or a reopened worker that finishes a second time stays
/// hidden.
#[test]
fn run_next_lists_each_finished_session_once() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-001-impl",
        "DEMO-KB-001",
        Stage::Done,
    );

    let listed = check_once(&test_tools);
    forget_minute_pass(&test_tools);
    let next_pass = check_once(&test_tools);
    // The card returns to work, so the worker leaves the listed state.
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-001".to_owned(), Stage::Active);
    forget_minute_pass(&test_tools);
    let working_pass = check_once(&test_tools);
    // The card's work is over again.
    test_tools
        .cards
        .stages
        .insert("DEMO-KB-001".to_owned(), Stage::Done);
    forget_minute_pass(&test_tools);
    let finished_again = check_once(&test_tools);

    assert_eq!(
        listed,
        "to-close demo-kb-001-impl: DEMO-KB-001 done; run hub clean"
    );
    assert_eq!(next_pass, "timeout (hub -)");
    assert_eq!(working_pass, "timeout (hub -)");
    assert_eq!(
        finished_again,
        "to-close demo-kb-001-impl: DEMO-KB-001 done; run hub clean"
    );
}

/// An old hub that `run_clean` keeps while the user is in its pane must
/// be named again once the user leaves. Otherwise its tab stays open
/// until someone closes it by hand.
#[test]
fn run_next_relists_hub_kept_for_focus() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_kanban-hub-3".to_owned()),
        ..make_agent("kanban-hub-3", AgentStatus::Idle)
    });
    let handoff = r#"{"at":"2026-11-11T22:00:00Z","event":"handoff","old":"kanban-hub-3","old_session":"ses_kanban-hub-3","tab":"w1:t-kanban-hub-3","new":"kanban-hub-4"}"#;
    fs::write(test_tools.run_path().join("events.jsonl"), handoff).unwrap();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let listed = check_once(&test_tools);
    // The user steps into the old hub's pane as the hub runs clean.
    test_tools.herdr.agents[0].focused = true;
    let kept = run_clean(&test_tools.tools(), &test_tools.run(), false, &now).unwrap();
    // The user leaves the pane.
    test_tools.herdr.agents[0].focused = false;
    forget_minute_pass(&test_tools);
    let named_again = check_once(&test_tools);

    assert_eq!(listed, "to-close kanban-hub-3: handed off; run hub clean");
    assert_eq!(
        kept.lines,
        ["kept kanban-hub-3: user in pane", "nothing to close"]
    );
    assert_eq!(named_again, listed);
}

/// An old hub kept because a busy shell shares its tab is named once.
/// Naming it again after each clean wakes the hub for nothing while the
/// shell runs.
#[test]
fn run_next_names_shell_kept_hub_once() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_kanban-hub-3".to_owned()),
        ..make_agent("kanban-hub-3", AgentStatus::Idle)
    });
    // A shell whose process the fake cannot read counts as busy.
    test_tools.herdr.on_list_panes = Some(Box::new(|| {
        vec![Pane {
            pane_id: "w1:p-shell".to_owned(),
            tab_id: "w1:t-kanban-hub-3".to_owned(),
            focused: false,
            has_agent: false,
        }]
    }));
    let handoff = r#"{"at":"2026-11-11T22:00:00Z","event":"handoff","old":"kanban-hub-3","old_session":"ses_kanban-hub-3","tab":"w1:t-kanban-hub-3","new":"kanban-hub-4"}"#;
    fs::write(test_tools.run_path().join("events.jsonl"), handoff).unwrap();
    let now = make_time("2026-11-11T22:14:00+00:00[UTC]");

    let listed = check_once(&test_tools);
    let kept = run_clean(&test_tools.tools(), &test_tools.run(), false, &now).unwrap();
    forget_minute_pass(&test_tools);
    let after_clean = check_once(&test_tools);

    assert_eq!(listed, "to-close kanban-hub-3: handed off; run hub clean");
    assert_eq!(
        kept.lines,
        [
            "kept kanban-hub-3: shell in use in pane w1:p-shell",
            "nothing to close"
        ]
    );
    assert_eq!(after_clean, "timeout (hub -)");
}

/// A finished worker over the handoff limit gets no handoff ask. The
/// ask makes a worker the user is reviewing write a handoff nobody
/// needs, and once `run_clean` parks it, the held ask reopens it.
#[test]
fn run_next_skips_handoff_of_finished_worker() {
    let mut test_tools = TestTools::new();
    add_finished_worker(
        &mut test_tools,
        "demo-kb-007-impl",
        "DEMO-KB-007",
        Stage::InReview,
    );
    let folder = test_tools.path().to_owned();
    let step = OpenCodeRow {
        session: "ses_demo-kb-007-impl",
        kind: "assistant",
        updated_ms: 0,
        data: json!({"tokens": {"input": 152_000, "cache": {"read": 0, "write": 0}}}),
    };
    write_opencode_db(&test_tools.build_opencode_path(), &[step]);
    write_opencode_session(
        &test_tools.build_opencode_path(),
        "ses_demo-kb-007-impl",
        &folder,
    );

    let first = check_once(&test_tools);
    forget_minute_pass(&test_tools);
    check_once(&test_tools);

    assert_eq!(
        first,
        "to-park demo-kb-007-impl: DEMO-KB-007 in-review; run hub clean"
    );
    assert!(test_tools.herdr.closed_tabs.borrow().is_empty());
    assert!(test_tools.herdr.prompts.borrow().is_empty());
}

/// Session reviews are off by default, since the user does not want
/// every hub starting new sessions. With no `--start-reviews`, a due
/// review must start nothing.
#[test]
fn run_next_starts_no_review_without_flag() {
    let mut test_tools = TestTools::new();
    add_due_review(&mut test_tools);

    let line = check_once(&test_tools);

    assert_eq!(line, "timeout (hub -)");
    assert!(test_tools.herdr.created_tabs.borrow().is_empty());
}

/// With `--start-reviews`, every hub that hands off gets a session
/// review, which hubs used to start by hand at high effort. The review
/// waits until the old hub's tab is gone, since its handoff tells the
/// reviewer so, and starts only once. A second start would review the
/// same hub twice.
#[test]
fn run_next_starts_review_once_old_closes() {
    let mut test_tools = TestTools::new();
    let review = add_due_review(&mut test_tools);
    test_tools.herdr.agents.push(Agent {
        session_id: Some("ses_kanban-hub-1".to_owned()),
        ..make_agent("kanban-hub-1", AgentStatus::Working)
    });

    let while_open = check_once_starting_reviews(&test_tools);
    test_tools
        .herdr
        .agents
        .retain(|agent| agent.name != "kanban-hub-1");
    let after_close = check_once_starting_reviews(&test_tools);
    let next_check = check_once_starting_reviews(&test_tools);

    assert_eq!(while_open, "timeout (hub -)");
    assert_eq!(after_close, "review started review-kanban-hub-1 (hub -)");
    assert_eq!(next_check, "timeout (hub -)");
    let created_tabs = test_tools.herdr.created_tabs.borrow();
    assert_eq!(created_tabs.len(), 1);
    assert_eq!(created_tabs[0].0, "w1");
    assert_eq!(created_tabs[0].1.label, "review-kanban-hub-1");
    assert_eq!(
        test_tools.herdr.started.borrow()[0].args[..2],
        ["--model", "claude-code/claude-opus-5-5#high"]
    );
    let prompts = test_tools.herdr.prompts.borrow();
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].0, "review-kanban-hub-1");
    assert!(prompts[0].1.contains(&review.display().to_string()));
}

/// A review session's title is its name and then the heading of its
/// review handoff, which names the hub it reviews. Without the name,
/// the user cannot find the review by the name Herdr shows.
#[test]
fn start_due_review_titles_review_session() {
    let mut test_tools = TestTools::new();
    let review = add_due_review(&mut test_tools);
    fs::create_dir_all(review.parent().unwrap()).unwrap();
    fs::write(
        &review,
        "# Handoff: session review of the hub kanban-hub-1\n",
    )
    .unwrap();

    check_once_starting_reviews(&test_tools);

    assert_eq!(
        test_tools.herdr.started.borrow()[0].args,
        [
            "--model",
            "claude-code/claude-opus-5-5#high",
            "--title",
            "review-kanban-hub-1 session review of the hub kanban-hub-1",
            "--auto"
        ]
    );
}

/// An older `hub` recorded reviews of Pi hubs and then skipped them.
/// session-review now reads Pi sessions, so such a review must start
/// like any other, or that hub is never reviewed.
#[test]
fn start_due_review_starts_pi_hub_review() {
    let mut test_tools = TestTools::new();
    add_due_review(&mut test_tools);
    let events = test_tools.run_path().join("events.jsonl");
    let mut handoff: Value = serde_json::from_str(&fs::read_to_string(&events).unwrap()).unwrap();
    handoff["old_session"] = json!("/x/sessions/2026-11-11T22-00-00-000Z_0a1b.jsonl");
    handoff["old_program"] = json!("pi");
    fs::write(&events, format!("{handoff}\n")).unwrap();

    let line = check_once_starting_reviews(&test_tools);

    assert_eq!(line, "review started review-kanban-hub-1 (hub -)");
}

/// A review that cannot start must reach the hub once, with the file
/// to start it from, or nobody reviews that hub. Trying again on every
/// check would print the same failure every 5 seconds.
#[test]
fn run_next_reports_failed_review_start_once() {
    let mut test_tools = TestTools::new();
    let review = add_due_review(&mut test_tools);
    test_tools
        .herdr
        .fail_next("create_tab", make_refusal(HerdrCode::Other(String::new())));

    let failed = check_once_starting_reviews(&test_tools);
    let next_check = check_once_starting_reviews(&test_tools);

    assert_eq!(
        failed,
        format!(
            "review not started for kanban-hub-1: Herdr said no; start it from {} with herdr-handoff (hub -)",
            review.display()
        )
    );
    assert_eq!(next_check, "timeout (hub -)");
}

/// A machine can hold several run folders, so a review that cannot
/// start because `rules.md` names no model must say which `rules.md`
/// to fix.
#[test]
fn run_next_names_rules_path_without_model() {
    let mut test_tools = TestTools::new();
    add_due_review(&mut test_tools);
    let rules = test_tools.run_path().join("rules.md");
    fs::write(&rules, "- start hubs on the user's pick\n").unwrap();

    let failed = check_once_starting_reviews(&test_tools);

    let reason = format!("{} has no live --model '...' rule", rules.display());
    assert!(failed.contains(&reason), "{failed}");
}

/// The review may already run, started by hand or by a `run_next`
/// whose line was never recorded because a newer one replaced it.
/// Starting it again would review the same hub twice, so a running
/// review must be recorded even though it prints no line.
#[test]
fn run_next_skips_review_already_running() {
    let mut test_tools = TestTools::new();
    add_due_review(&mut test_tools);
    test_tools
        .herdr
        .agents
        .push(make_agent("review-kanban-hub-1", AgentStatus::Working));

    let line = check_once_starting_reviews(&test_tools);
    // Once the review session is gone, the recorded start must still stop
    // a later check from starting a second one.
    test_tools
        .herdr
        .agents
        .retain(|agent| agent.name != "review-kanban-hub-1");
    let later_line = check_once_starting_reviews(&test_tools);

    assert_eq!(line, "timeout (hub -)");
    assert_eq!(later_line, "timeout (hub -)");
    assert!(test_tools.herdr.created_tabs.borrow().is_empty());
}

/// A hub started without `run_handoff` leaves the older hub open, and
/// nothing closes it or starts its review. The new hub must hear once
/// which command repairs that, not on every check.
#[test]
fn run_next_names_unadopted_hub_once() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        make_agent("kanban-hub-3", AgentStatus::Working),
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());

    let first = check_once(&test_tools);
    let second = check_once(&test_tools);

    assert_eq!(
        first,
        "no hub handoff for kanban-hub-3 -> hub adopt kanban-hub-3 (hub -)"
    );
    assert_eq!(second, "timeout (hub -)");
}

/// A hub that missed the reminder used to leave the older hub open for
/// good, since the reminder was spent for the whole run. Each new hub
/// must hear once of every older hub still open.
#[test]
fn run_next_reminds_each_new_hub_once() {
    let mut test_tools = TestTools::new();
    test_tools.herdr.agents = vec![
        make_agent("kanban-hub-4", AgentStatus::Working),
        make_agent("kanban-hub-3", AgentStatus::Working),
    ];
    test_tools.own_pane = Some("w1:kanban-hub-4".to_owned());
    check_once(&test_tools);
    test_tools.herdr.agents[0] = make_agent("kanban-hub-5", AgentStatus::Working);
    test_tools.own_pane = Some("w1:kanban-hub-5".to_owned());

    let line = check_once(&test_tools);

    assert_eq!(
        line,
        "no hub handoff for kanban-hub-3 -> hub adopt kanban-hub-3 (hub -)"
    );
}
