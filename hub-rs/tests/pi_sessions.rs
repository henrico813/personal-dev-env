//! Tests of Pi's session reads and model check. Each sample in
//! `tests/samples/pi` is a made-up session in the file format of Pi
//! 1.10.0.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use hub::external::programs::opencode::OpenCodeProgram;
use hub::external::programs::pi::PiProgram;
use hub::external::programs::{Program, ProgramName, Programs};

use common::{TempFolder, read_script_calls};

/// Returns the sample `name` as a Pi session ID, the absolute path of
/// its file. The sample `missing` has no file.
fn find_sample(name: &str) -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples/pi");
    folder.join(format!("{name}.jsonl")).display().to_string()
}

/// Runs `read` on Pi's adapter, taken from `Programs` as commands take it.
fn ask_pi<T>(read: impl FnOnce(&dyn Program) -> T) -> T {
    let opencode = OpenCodeProgram::new(PathBuf::from("unused.db"));
    let pi = PiProgram::new(
        PathBuf::from("unused-regent"),
        PathBuf::from("unused-pi"),
        PathBuf::from("unused-sessions"),
    );
    read(Programs::new(&opencode, &pi).get(ProgramName::Pi))
}

/// `hub handoff` refuses a Pi hub's model with this check before any
/// tab opens. Pi must list models with the launcher's arguments, since
/// only those load the bridge, whose models a regent hub runs on. The
/// `#level` the rules.md line carries is not part of Pi's model name.
#[test]
fn check_model_passes_regent_args_ignores_level() {
    let folder = TempFolder::new();
    let regent = folder.write_script("regent", "-ne\n-e\n/x/regent.ts\n-e\n/x/bridge.ts\n", "", 0);
    let pi_command = folder.write_script(
        "pi",
        "provider       model              context  max-out  thinking  images\n\
         claude-bridge  claude-sonnet-5-5  200K     64K      yes       yes\n",
        "",
        0,
    );
    let pi = PiProgram::new(regent, pi_command.clone(), PathBuf::from("unused-sessions"));

    let checked = pi.check_model("claude-bridge/claude-sonnet-5-5#medium");

    assert!(checked.is_ok(), "{checked:?}");
    assert_eq!(
        read_script_calls(&pi_command),
        [[
            "-ne",
            "-e",
            "/x/regent.ts",
            "-e",
            "/x/bridge.ts",
            "--list-models"
        ]],
    );
}

/// Returns Pi's context tokens for the sample `name`.
fn read_sample_context(name: &str) -> Option<u64> {
    ask_pi(|pi| pi.read_context_tokens(&find_sample(name)).unwrap())
}

/// A Pi hub is told to hand off by this number, so it must be the
/// context Pi sends next: the newest reply's whole count.
#[test]
fn read_context_tokens_counts_newest_reply() {
    assert_eq!(read_sample_context("plain"), Some(160));
}

/// A new hub's file may not exist yet, and that must read as no
/// context, not as an error on every status line.
#[test]
fn read_context_tokens_gives_none_before_file_exists() {
    assert_eq!(read_sample_context("missing"), None);
}

/// A compaction replaces the context, so replies before it must not
/// count, or the hub hands off right after Pi made room.
#[test]
fn read_context_tokens_stops_at_compaction() {
    assert_eq!(read_sample_context("compacted"), Some(110));
    assert_eq!(read_sample_context("compaction-no-reply"), None);
}

/// Pi sends only the active branch, so a longer reply on an abandoned
/// branch would make the hub hand off too early.
#[test]
fn read_context_tokens_skips_abandoned_branch() {
    assert_eq!(read_sample_context("abandoned-branch"), Some(44));
}

/// A failed reply's count is not what Pi sends next, so the read must
/// fall back to the reply before it.
#[test]
fn read_context_tokens_skips_failed_reply() {
    assert_eq!(read_sample_context("error"), Some(80));
}

/// Some providers end a turn with a reply that counts zero tokens. A
/// zero would hide the real context, so the hub would never hand off.
#[test]
fn read_context_tokens_skips_zero_reply() {
    assert_eq!(read_sample_context("zero-last-reply"), Some(13_365));
}

/// Pi saves the effort as a thinking level before the first reply. A
/// session with no saved level must say `default`, and one with no
/// reply yet gives nothing.
#[test]
fn read_first_reply_effort_finds_saved_level() {
    let cases = [
        ("zero-last-reply", Some("low")),
        ("plain", Some("default")),
        ("missing", None),
    ];

    for (name, expected) in cases {
        let effort = ask_pi(|pi| pi.read_first_reply_effort(&find_sample(name)).unwrap());

        assert_eq!(effort.as_deref(), expected, "{name}");
    }
}

/// Pi may be part way through a line when the hub reads it, and model
/// text often has characters of more than one byte. A line cut inside
/// one must be skipped like any partial line, or the read fails and
/// every status shows a problem line.
#[test]
fn read_context_tokens_skips_half_written_character() {
    let folder = TempFolder::new();
    let session = folder.path().join("cut.jsonl");
    let reply = r#"{"type":"message","id":"a1","parentId":null,"message":{"role":"assistant","usage":{"input":40,"output":10,"cacheRead":0,"cacheWrite":0},"stopReason":"stop"}}"#;
    let cut_line = r#"{"type":"message","id":"a2","parentId":"a1","note":"caf"#;
    let mut bytes = format!("{reply}\n{cut_line}").into_bytes();
    // The first of the two bytes of `é` in UTF-8.
    bytes.push("é".as_bytes()[0]);
    fs::write(&session, bytes).unwrap();
    let session = session.display().to_string();

    let tokens = ask_pi(|pi| pi.read_context_tokens(&session).unwrap());

    assert_eq!(tokens, Some(50));
}
