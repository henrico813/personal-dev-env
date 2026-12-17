//! Tests of Pi's session reads. Each sample in `tests/samples/pi` is a
//! made-up session in the file format of Pi 1.10.0.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use hub::external::programs::opencode::OpenCodeProgram;
use hub::external::programs::{Program, ProgramName, Programs};

use common::TempFolder;

/// Returns the sample `name` as a Pi session ID, the absolute path of
/// its file. The sample `missing` has no file.
fn find_sample(name: &str) -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples/pi");
    folder.join(format!("{name}.jsonl")).display().to_string()
}

/// Runs `read` on Pi's adapter, taken from `Programs` as commands take it.
fn ask_pi<T>(read: impl FnOnce(&dyn Program) -> T) -> T {
    let opencode = OpenCodeProgram::new(PathBuf::from("unused.db"));
    read(Programs::new(&opencode).get(ProgramName::Pi))
}

/// A Pi hub is told to hand off by this number, so it must be the
/// context Pi sends next. Replies off the active branch, before the
/// last compaction, or ended by an error, abort or deferral must not
/// count, or the hub hands off too early or never. A reply that counts
/// zero, like the bridge's closing one, is skipped, and a file Pi has
/// not written yet gives none.
#[test]
fn read_context_tokens_follows_pi_context_rule() {
    let cases = [
        ("plain", Some(160)),
        ("compacted", Some(110)),
        ("compaction-no-reply", None),
        ("compaction-own-usage", None),
        ("abandoned-branch", Some(44)),
        ("error", Some(80)),
        ("aborted", Some(70)),
        ("deferred", Some(90)),
        ("cut-off", Some(60)),
        ("bridge", Some(13_365)),
        ("missing", None),
    ];

    for (name, expected) in cases {
        let tokens = ask_pi(|pi| pi.read_context_tokens(&find_sample(name)).unwrap());

        assert_eq!(tokens, expected, "{name}");
    }
}

/// Pi saves the effort as a thinking level before the first reply. A
/// session with no saved level must say `default`, and one with no
/// reply yet gives nothing.
#[test]
fn read_first_reply_effort_finds_saved_level() {
    let cases = [
        ("bridge", Some("low")),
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

/// A session can switch models, so the newest reply's model must come
/// back, in the `provider/model` form Pi's `--model` takes.
#[test]
fn read_model_names_newest_model_with_provider() {
    let model = ask_pi(|pi| pi.read_model(&find_sample("bridge")).unwrap());

    assert_eq!(model.as_deref(), Some("claude-bridge/claude-haiku-5-5"));
}
