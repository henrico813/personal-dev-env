//! Reads what the hub needs from Pi, the program a regent hub runs in.
//! `read_regent_pi_args` runs `regent --pi-args`. The two readers take
//! a Pi session file, the JSONL file Herdr names as a Pi agent's
//! session. Each line of it is one entry, such as a reply or a change
//! of thinking level.

use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// Returns the arguments `regent` gives Pi, one for each line that
/// `regent --pi-args` prints, such as `-ne`, `-e` and the path of the
/// regent extension. A hub that `hub handoff` starts then loads the
/// same extensions as one the user starts with `regent`.
///
/// # Errors
///
/// When `regent` cannot run, or exits with an error. The message holds
/// its error output.
pub fn read_regent_pi_args(regent: &Path) -> io::Result<Vec<String>> {
    let output = Command::new(regent).arg("--pi-args").output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(format!(
            "{} --pi-args ended with {}: {}",
            regent.display(),
            output.status,
            stderr.trim()
        )));
    }
    let printed = String::from_utf8_lossy(&output.stdout);
    Ok(printed.lines().map(str::to_owned).collect())
}

/// Returns the thinking level of the session's first reply, `default`
/// when no level came before it, or `None` before any reply. The level
/// is the newest `thinking_level_change` entry before the reply, which
/// Pi writes when the session starts, such as `"thinkingLevel":"medium"`.
///
/// # Errors
///
/// When the file exists but cannot be read.
pub fn read_first_reply_effort(session_file: &Path) -> io::Result<Option<String>> {
    let mut level = None;
    for entry in read_entries(session_file)? {
        if entry["type"] == "thinking_level_change" {
            level = entry["thinkingLevel"].as_str().map(str::to_owned);
        } else if is_reply(&entry) {
            return Ok(Some(level.unwrap_or_else(|| "default".to_owned())));
        }
    }
    Ok(None)
}

/// Returns the context of the newest reply whose context is not zero,
/// or `None` before any. The context is the reply's input and cache
/// tokens, as the OpenCode reader counts them. Replies that count zero
/// are skipped.
///
/// # Errors
///
/// When the file exists but cannot be read.
pub fn read_context_tokens(session_file: &Path) -> io::Result<Option<u64>> {
    let newest = read_entries(session_file)?
        .iter()
        .filter(|entry| is_reply(entry))
        .map(|entry| {
            let usage = &entry["message"]["usage"];
            ["input", "cacheRead", "cacheWrite"]
                .into_iter()
                .map(|field| usage[field].as_u64().unwrap_or(0))
                .sum::<u64>()
        })
        .filter(|tokens| *tokens > 0)
        .next_back();
    Ok(newest)
}

/// Tells whether a session entry is a reply from the model.
fn is_reply(entry: &Value) -> bool {
    entry["type"] == "message" && entry["message"]["role"] == "assistant"
}

/// Returns the file's entries, or none when the file does not exist
/// yet. A line that is not JSON, such as one Pi is still writing, is
/// skipped.
fn read_entries(session_file: &Path) -> io::Result<Vec<Value>> {
    let text = match fs::read_to_string(session_file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    Ok(text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hub's context ends every `hub next` line and tells it when to
    /// hand off. Reading an older reply, or a stopped reply's zero,
    /// would keep a regent hub from ever handing off.
    #[test]
    fn read_context_tokens_counts_newest_nonzero_reply() {
        let path = std::env::temp_dir().join(format!("hub-pi-context-{}", std::process::id()));
        let lines = [
            r#"{"type":"session","version":3,"id":"s1"}"#,
            r#"{"type":"message","message":{"role":"assistant","usage":{"input":10,"cacheRead":1000,"cacheWrite":0}}}"#,
            r#"{"type":"message","message":{"role":"user","content":"next"}}"#,
            r#"{"type":"message","message":{"role":"assistant","usage":{"input":20,"cacheRead":2000,"cacheWrite":5}}}"#,
            r#"{"type":"message","message":{"role":"assistant","usage":{"input":0,"cacheRead":0,"cacheWrite":0}}}"#,
        ];
        fs::write(&path, lines.join("\n")).unwrap();

        let tokens = read_context_tokens(&path);

        fs::remove_file(&path).unwrap();
        assert_eq!(tokens.unwrap(), Some(2025));
    }
}
