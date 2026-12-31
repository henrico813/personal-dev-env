//! Tests of the built `hub` program that no one command owns, such
//! as the exit code of each kind of failure.

use std::fs;
use std::io;
use std::process::{Command, Stdio};

use crate::common::TempFolder;

/// Scripts and hubs tell a tool failure (1), wrong usage (2), and a
/// stopped command (3) apart by exit code, and a tool failure also
/// shows Herdr's or `card`'s own words. The `no-report` case finds its
/// run folder through `HUB_RUN` alone, as a worker's pane gives it.
/// The `auto-other-reply` case also checks that `hub auto approve`
/// takes the run number before the reply. The `auto-no-run` case
/// checks that `hub auto` steps never search for a folder, since a
/// search would write into the user's usual hub's folder. The
/// `board-json-card` case checks that `hub board --json` still exits 0
/// when `card` fails, since the failure goes into its reply instead.
/// The `board-todo-dump` case checks that `--todo` fails beside a flag
/// that excludes `--json`, since clap would otherwise drop `--todo`
/// without a word.
/// In the `flag-no-why` case Herdr's empty reply would fail any call,
/// so exit code 3 shows that the refusal comes before a mark is set.
/// The clap cases pin rules that help does not show, such as
/// `launch` needing `--model` or `--successor`, and an OpenCode
/// `--harness` needing `--model` too. The
/// `waiting-ignores-run` case checks that `hub waiting` reads no
/// `--run`, since every hub on a PC shares the question numbers.
/// The `ask-wait-pick` case checks that a question cannot both wait
/// and go on with a pick.
#[test]
fn hub_exit_code_follows_failure_kind() {
    struct Case {
        name: &'static str,
        herdr_stdout: &'static str,
        herdr_exit_code: i32,
        args: &'static [&'static str],
        /// Sets `HUB_RUN` to an empty run folder in the child.
        hub_run: bool,
        exit_code: i32,
        says: &'static str,
    }
    let cases = [
        Case {
            name: "herdr",
            herdr_stdout: r#"{"error":{"code":"server_unavailable","message":"herdr server is not running"}}"#,
            herdr_exit_code: 1,
            args: &["flag", "docs-fix", "--why", "review the plan"],
            hub_run: false,
            exit_code: 1,
            says: "hub: herdr server is not running\n",
        },
        Case {
            name: "status-herdr",
            herdr_stdout: r#"{"error":{"code":"server_unavailable","message":"herdr server is not running"}}"#,
            herdr_exit_code: 1,
            args: &["status"],
            hub_run: true,
            exit_code: 1,
            says: "hub: herdr server is not running\n",
        },
        Case {
            name: "no-hub",
            herdr_stdout: r#"{"result":{"agents":[],"workspaces":[]}}"#,
            herdr_exit_code: 0,
            args: &["go"],
            hub_run: false,
            exit_code: 3,
            says: "hub: no hub is running\n",
        },
        Case {
            name: "go-unknown-session",
            herdr_stdout: r#"{"error":{"code":"agent_not_found","message":"agent target docs-fix not found"}}"#,
            herdr_exit_code: 1,
            args: &["go", "docs-fix"],
            hub_run: false,
            exit_code: 3,
            says: "hub: no such session: docs-fix\n",
        },
        Case {
            name: "bad-flag",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["flag", "--bogus", "docs-fix"],
            hub_run: false,
            exit_code: 2,
            says: "--bogus",
        },
        Case {
            name: "bad-name",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["flag", "Docs/Fix"],
            hub_run: false,
            exit_code: 2,
            says: "hub: Docs/Fix is not an agent name\n",
        },
        Case {
            name: "flag-no-why",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["flag", "docs-fix"],
            hub_run: false,
            exit_code: 3,
            says: "hub: flag needs --why\n",
        },
        Case {
            name: "answer-wait-drop",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["answer", "--wait", "sq:9", "--drop", "not needed"],
            hub_run: false,
            exit_code: 3,
            says: "hub: no session question sq:9 waits",
        },
        Case {
            name: "ask-session-pick",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["ask", "--session", "docs-fix", "question.md", "--pick"],
            hub_run: false,
            exit_code: 2,
            says: "--pick",
        },
        Case {
            name: "ask-wait-pick",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["ask", "--wait", "merge", "--pick", "DEMO-1", "q.md"],
            hub_run: false,
            exit_code: 2,
            says: "cannot be used with '--pick'",
        },
        Case {
            name: "machine-on-go",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["--machine", "laptop", "go"],
            hub_run: false,
            exit_code: 2,
            says: "hub: go works on this machine only\n",
        },
        Case {
            name: "no-report",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["read", "docs-fix"],
            hub_run: true,
            exit_code: 3,
            says: "hub: no unread report from docs-fix\n",
        },
        Case {
            name: "send-gone",
            herdr_stdout: r#"{"error":{"code":"agent_not_found","message":"agent target docs-fix not found"}}"#,
            herdr_exit_code: 1,
            args: &["send", "docs-fix", "Rebase on main."],
            hub_run: true,
            exit_code: 1,
            says: "hub: not sent docs-fix: the session is gone\n",
        },
        Case {
            name: "send-no-text",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["send", "docs-fix"],
            hub_run: true,
            exit_code: 2,
            says: "MESSAGE",
        },
        Case {
            name: "no-run-folder",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["note", "merged #9"],
            hub_run: false,
            exit_code: 2,
            says: "hub: no run folder; no hub here wrote events yet, so pass --run DIR\n",
        },
        Case {
            name: "auto-no-run",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["auto", "now"],
            hub_run: false,
            exit_code: 2,
            says: "hub: no run folder; pass --run DIR or set HUB_RUN\n",
        },
        Case {
            name: "auto-todo-card",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["auto", "todo"],
            hub_run: true,
            exit_code: 1,
            says: "hub: card: no default vault\n",
        },
        Case {
            name: "board-json-card",
            herdr_stdout: r#"{"result":{"agents":[],"workspaces":[]}}"#,
            herdr_exit_code: 0,
            args: &["board", "--json"],
            hub_run: false,
            exit_code: 0,
            says: "",
        },
        Case {
            name: "board-todo-dump",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["board", "--dump", "--todo"],
            hub_run: false,
            exit_code: 2,
            says: "--todo",
        },
        Case {
            name: "auto-other-reply",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["auto", "approve", "2", "go"],
            hub_run: true,
            exit_code: 3,
            says: "hub: the reply is not 'approve run 2'; nothing was approved\n",
        },
        Case {
            name: "launch-needs-model",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["launch", "demo-impl", "handoff.md"],
            hub_run: false,
            exit_code: 2,
            says: "--model <MODEL>",
        },
        Case {
            name: "launch-opencode-harness-needs-model",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["launch", "--harness", "opencode", "demo-impl", "handoff.md"],
            hub_run: true,
            exit_code: 2,
            says: "hub: --model is required for an OpenCode worker\n",
        },
        Case {
            name: "clean-open-runs-with-run",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["clean", "--open-runs", "--run", "/no/such/run"],
            hub_run: false,
            exit_code: 2,
            says: "'--open-runs' cannot be used with '--run <DIR>'",
        },
        Case {
            name: "at-needs-to-or-all",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["at", "10:00", "--file", "message.txt"],
            hub_run: false,
            exit_code: 2,
            says: "--to <NAME>...",
        },
        Case {
            name: "wait-needs-pid-or-file",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["wait", "demo-impl", "--deadline", "5"],
            hub_run: false,
            exit_code: 2,
            says: "--pid <PID>",
        },
        Case {
            name: "watch-job-by-watch",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["watch", "job", "nojob", "--by-watch"],
            hub_run: false,
            exit_code: 3,
            says: "hub: no job nojob in",
        },
        Case {
            name: "waiting-ignores-run",
            herdr_stdout: "",
            herdr_exit_code: 0,
            args: &["waiting", "--run", "/no/such/run"],
            hub_run: false,
            exit_code: 0,
            says: "",
        },
    ];

    for case in cases {
        let folder = TempFolder::new();
        folder.write_script("herdr", case.herdr_stdout, "", case.herdr_exit_code);
        // Every case gets a `card` that fails as it does without a vault.
        folder.write_script("card", "", "card: no default vault\n", 1);

        // The child gets only these variables, so the user's own Herdr
        // is never reached.
        let mut command = Command::new(env!("CARGO_BIN_EXE_hub"));
        command
            .args(case.args)
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", folder.path().display()))
            .env("HOME", folder.path())
            .env("HERDR_SOCKET_PATH", folder.path().join("herdr.sock"));
        if case.hub_run {
            let run = folder.path().join("run");
            fs::create_dir(&run).unwrap();
            command.env("HUB_RUN", run);
        }
        let output = command.output().unwrap();

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(case.exit_code), "{}", case.name);
        assert!(stderr.contains(case.says), "{}: {stderr}", case.name);
    }
}

/// A reader that closes early, as `head` does, must leave the exit code
/// at 0 with no panic text. The hub used to panic there and exit 101,
/// which is none of the hub's exit codes, so scripts saw a failure.
#[test]
fn hub_output_stops_quietly_when_reader_closes() {
    let folder = TempFolder::new();
    let answer = r#"{"result":{"agent":{"name":"docs-fix","agent":"opencode",
        "agent_status":"idle","pane_id":"w4:p2","workspace_id":"w4","tab_id":"w4:t2",
        "focused":false,"state_change_seq":1288}}}"#;
    folder.write_script("herdr", answer, "", 0);
    // Dropping the reading end first makes the hub's first write fail.
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);

    let output = Command::new(env!("CARGO_BIN_EXE_hub"))
        .args(["flag", "docs-fix", "--why", "review the plan"])
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", folder.path().display()))
        .env("HOME", folder.path())
        .env("HERDR_SOCKET_PATH", folder.path().join("herdr.sock"))
        .stdout(Stdio::from(writer))
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}
