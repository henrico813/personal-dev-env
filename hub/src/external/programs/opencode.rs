//! Reads sessions from this machine's OpenCode database. It opens the
//! database read-only and builds OpenCode's start arguments, for
//! `OpenCodeProgram`. Read `count_trusted_context` and
//! `judge_activity` for the two rules this file holds; the rest are
//! queries.

use std::fmt;
use std::path::{Path, PathBuf};

use jiff::{Timestamp, Zoned};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::Value;

use super::{
    Activity, ActivityWord, Program, ProgramError, ProgramName, ProgramStart, Role, SessionStep,
    SessionTimes, StartRequest, StepUsage, Subagent, TokenCounts, ToolCall, Transcript,
    TranscriptEntry, UserMessage,
};

/// OpenCode, whose session IDs start with `ses_`.
pub const PROGRAM: ProgramName = ProgramName {
    saved_name: "opencode",
    display_name: "OpenCode",
    herdr_kind: "opencode",
    session_variable: "OPENCODE_SESSION_ID",
    has_id_shape: is_opencode_id,
};

/// A session with no tool running that changed nothing for this long
/// has stopped.
const QUIET_MS: i64 = 2 * 60 * 1000;

/// The OpenCode `Program`. A machine with no OpenCode database reads
/// as one with no sessions.
pub struct OpenCodeProgram {
    database: OpenCodeDb,
}

impl OpenCodeProgram {
    /// Reads the database at `path`.
    pub fn new(path: PathBuf) -> OpenCodeProgram {
        OpenCodeProgram {
            database: OpenCodeDb { path },
        }
    }

    /// Reads the database OpenCode keeps under `home`,
    /// `.local/share/opencode/opencode.db`.
    pub fn from_home(home: &Path) -> OpenCodeProgram {
        OpenCodeProgram::new(home.join(".local/share/opencode/opencode.db"))
    }
}

/// Tells whether `id` has the shape of an OpenCode session ID.
fn is_opencode_id(id: &str) -> bool {
    id.starts_with("ses_")
}

impl Program for OpenCodeProgram {
    fn name(&self) -> ProgramName {
        PROGRAM
    }

    fn read_context_tokens(&self, session: &str) -> Result<Option<u64>, ProgramError> {
        Ok(self.database.read_context_tokens(session)?)
    }

    fn read_first_reply_effort(&self, session: &str) -> Result<Option<String>, ProgramError> {
        Ok(self.database.read_first_reply_effort(session)?)
    }

    fn read_model(&self, session: &str) -> Result<Option<String>, ProgramError> {
        Ok(self.database.read_model(session)?)
    }

    fn read_activity(&self, session: &str, now: &Zoned) -> Result<Option<Activity>, ProgramError> {
        Ok(self.database.read_activity(session, now)?)
    }

    fn find_session_folder(&self, session: &str) -> Result<Option<PathBuf>, ProgramError> {
        Ok(self.database.find_session(session)?)
    }

    fn read_session_times(&self, session: &str) -> Result<Option<SessionTimes>, ProgramError> {
        Ok(self.database.read_session_times(session)?)
    }

    fn read_user_messages_since(
        &self,
        session: &str,
        since: Timestamp,
    ) -> Result<Vec<UserMessage>, ProgramError> {
        Ok(self.database.read_user_messages_since(session, since)?)
    }

    fn read_all_user_messages_since(
        &self,
        since: Timestamp,
    ) -> Result<Vec<UserMessage>, ProgramError> {
        Ok(self.database.read_all_user_messages_since(since)?)
    }

    fn read_transcript(&self, session: &str) -> Result<Option<Transcript>, ProgramError> {
        Ok(self.database.read_transcript(session)?)
    }

    fn list_steps_between(
        &self,
        start: Timestamp,
        end: Timestamp,
    ) -> Result<Vec<SessionStep>, ProgramError> {
        Ok(self.database.list_steps_between(start, end)?)
    }

    /// PDE's `opencode` launcher reads `--model` and `--title` only
    /// before its other arguments, so `--auto` comes last.
    fn build_start(&self, request: &StartRequest) -> Result<ProgramStart, ProgramError> {
        let args = vec![
            "--model".to_owned(),
            request.model.clone(),
            "--title".to_owned(),
            request.title.clone(),
            "--auto".to_owned(),
        ];
        Ok(ProgramStart {
            kind: PROGRAM.herdr_kind,
            args,
        })
    }

    /// `--session` with an ID OpenCode does not have starts an empty
    /// session, so `reopen_session` finds the session first.
    fn build_reopen(&self, session: &str) -> Result<ProgramStart, ProgramError> {
        let args = vec![
            "--session".to_owned(),
            session.to_owned(),
            "--auto".to_owned(),
        ];
        Ok(ProgramStart {
            kind: PROGRAM.herdr_kind,
            args,
        })
    }

    fn can_start(&self, _role: Role) -> bool {
        true
    }

    /// OpenCode starts any model, so a model it lacks shows at the
    /// first reply, as `hub handoff`'s effort check reports.
    fn check_model(&self, _model: &str) -> Result<(), ProgramError> {
        Ok(())
    }
}

/// The OpenCode database, opened read-only for each read.
struct OpenCodeDb {
    path: PathBuf,
}

/// One model step's token counts.
struct TokenStep {
    input: u64,
    cache_read: u64,
    cache_write: u64,
}

/// One message row, as `judge_activity` and `find_last_tool` read it.
struct MessageRow {
    kind: String,
    updated_ms: i64,
    data: Value,
}

/// A database read that failed.
#[derive(Debug)]
enum OpenCodeError {
    /// Locked, or its tables changed.
    Database(rusqlite::Error),
    /// A row whose JSON does not parse.
    BadRow(String),
}

impl fmt::Display for OpenCodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenCodeError::Database(error) => {
                write!(formatter, "cannot read the OpenCode database: {error}")
            }
            OpenCodeError::BadRow(message) => formatter.write_str(message),
        }
    }
}

/// Keeps only the message, which is all `hub` prints for a failed read.
impl From<OpenCodeError> for ProgramError {
    fn from(error: OpenCodeError) -> ProgramError {
        ProgramError::Read(error.to_string())
    }
}

impl OpenCodeDb {
    /// Returns the context of the newest trusted step, or `None` when
    /// there is none. A missing database file reads as no rows.
    pub(crate) fn read_context_tokens(&self, session: &str) -> Result<Option<u64>, OpenCodeError> {
        let Some(connection) = self.open()? else {
            return Ok(None);
        };
        let mut statement = connection
            .prepare(
                "select coalesce(json_extract(data, '$.tokens.input'), 0), \
                 coalesce(json_extract(data, '$.tokens.cache.read'), 0), \
                 coalesce(json_extract(data, '$.tokens.cache.write'), 0) \
                 from session_message \
                 where session_id = ?1 and type = 'assistant' order by seq",
            )
            .map_err(OpenCodeError::Database)?;
        let raw_steps = statement
            .query_map([session], |row| {
                // SQLite stores integers signed; a negative count reads as zero.
                let read_count = |index| row.get::<_, i64>(index).map(|value| value.max(0) as u64);
                Ok(TokenStep {
                    input: read_count(0)?,
                    cache_read: read_count(1)?,
                    cache_write: read_count(2)?,
                })
            })
            .map_err(OpenCodeError::Database)?;
        let mut steps = Vec::new();
        for raw_step in raw_steps {
            steps.push(raw_step.map_err(OpenCodeError::Database)?);
        }
        Ok(count_trusted_context(steps))
    }

    /// Returns the first reply's reasoning effort, `default` when it
    /// names none, or `None` before any reply. A later switch of effort
    /// does not count, since the first reply shows how the session
    /// started.
    pub(crate) fn read_first_reply_effort(
        &self,
        session: &str,
    ) -> Result<Option<String>, OpenCodeError> {
        let Some(connection) = self.open()? else {
            return Ok(None);
        };
        let data: Option<String> = connection
            .query_row(
                "select data from session_message \
                 where session_id = ?1 and type = 'assistant' order by seq limit 1",
                [session],
                |row| row.get(0),
            )
            .optional()
            .map_err(OpenCodeError::Database)?;
        let Some(data) = data else {
            return Ok(None);
        };
        let reply = parse_row_data(&data)?;
        let effort = reply
            .pointer("/model/variant")
            .and_then(Value::as_str)
            .unwrap_or("default");
        Ok(Some(effort.to_owned()))
    }

    /// Returns the newest reply's model and effort as `--model` takes
    /// them, such as `claude-code/claude-opus-5-5[1m]#high`, or `None`
    /// before any reply. A reply that names no effort gives no `#` part.
    pub(crate) fn read_model(&self, session: &str) -> Result<Option<String>, OpenCodeError> {
        let Some(connection) = self.open()? else {
            return Ok(None);
        };
        let data: Option<String> = connection
            .query_row(
                "select data from session_message \
                 where session_id = ?1 and type = 'assistant' order by seq desc limit 1",
                [session],
                |row| row.get(0),
            )
            .optional()
            .map_err(OpenCodeError::Database)?;
        let Some(data) = data else {
            return Ok(None);
        };
        let reply = parse_row_data(&data)?;
        let read_pointer_text = |pointer| reply.pointer(pointer).and_then(Value::as_str);
        let (Some(provider), Some(id)) = (
            read_pointer_text("/model/providerID"),
            read_pointer_text("/model/id"),
        ) else {
            return Err(OpenCodeError::BadRow(
                "the newest OpenCode reply names no model".to_owned(),
            ));
        };
        Ok(Some(match read_pointer_text("/model/variant") {
            Some(effort) => format!("{provider}/{id}#{effort}"),
            None => format!("{provider}/{id}"),
        }))
    }

    /// Returns what `run_alive` shows, or `None` for an unknown session.
    pub(crate) fn read_activity(
        &self,
        session: &str,
        now: &Zoned,
    ) -> Result<Option<Activity>, OpenCodeError> {
        let Some(connection) = self.open()? else {
            return Ok(None);
        };
        let mut statement = connection
            .prepare(
                "select type, time_updated, data from session_message \
                 where session_id = ?1 order by seq desc",
            )
            .map_err(OpenCodeError::Database)?;
        let raw_rows = statement
            .query_map([session], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(OpenCodeError::Database)?;
        let mut rows = Vec::new();
        for raw_row in raw_rows {
            let (kind, updated_ms, data) = raw_row.map_err(OpenCodeError::Database)?;
            rows.push(MessageRow {
                kind,
                updated_ms,
                data: parse_row_data(&data)?,
            });
        }
        let Some(newest) = rows.first() else {
            return Ok(None);
        };
        let newest_at = Timestamp::from_millisecond(newest.updated_ms).map_err(|error| {
            OpenCodeError::BadRow(format!("an OpenCode message has a bad time: {error}"))
        })?;
        Ok(Some(Activity {
            message_count: rows.len(),
            newest: newest_at,
            last_tool: find_last_tool(&rows),
            word: judge_activity(newest, now.timestamp().as_millisecond()),
        }))
    }

    /// Returns the folder a session works in, from the `session_v2`
    /// table, or `None` when the database lacks the session. OpenCode
    /// no longer writes new sessions to its older `session` table.
    fn find_session(&self, session: &str) -> Result<Option<PathBuf>, OpenCodeError> {
        let Some(connection) = self.open()? else {
            return Ok(None);
        };
        let directory: Option<String> = connection
            .query_row(
                "select directory from session_v2 where id = ?1",
                [session],
                |row| row.get(0),
            )
            .optional()
            .map_err(OpenCodeError::Database)?;
        Ok(directory.map(PathBuf::from))
    }

    /// Returns when a session started and last changed, from the
    /// `session_v2` table, or `None` when the database lacks the
    /// session.
    pub(crate) fn read_session_times(
        &self,
        session: &str,
    ) -> Result<Option<SessionTimes>, OpenCodeError> {
        let Some(connection) = self.open()? else {
            return Ok(None);
        };
        connection
            .query_row(
                "select time_created, time_updated from session_v2 where id = ?1",
                [session],
                |row| {
                    Ok(SessionTimes {
                        created_ms: row.get(0)?,
                        updated_ms: row.get(1)?,
                    })
                },
            )
            .optional()
            .map_err(OpenCodeError::Database)
    }

    /// Returns the session's user messages sent at or after `since`,
    /// oldest first. Leaves out the first one, the prompt that started
    /// the session.
    pub(crate) fn read_user_messages_since(
        &self,
        session: &str,
        since: Timestamp,
    ) -> Result<Vec<UserMessage>, OpenCodeError> {
        let Some(connection) = self.open()? else {
            return Ok(Vec::new());
        };
        query_user_messages(
            &connection,
            "select session_id, time_created, coalesce(json_extract(data, '$.text'), '') \
             from session_message \
             where session_id = ?1 and type = 'user' and time_created >= ?2 \
             and seq > (select min(seq) from session_message \
                        where session_id = ?1 and type = 'user') \
             order by seq",
            params![session, since.as_millisecond()],
        )
    }

    /// Returns every top-level session's user messages sent at or after
    /// `since`, oldest first. Leaves out subagent sessions, since their
    /// parent agent types their later prompts, and each session's first
    /// message, the prompt that started it.
    pub(crate) fn read_all_user_messages_since(
        &self,
        since: Timestamp,
    ) -> Result<Vec<UserMessage>, OpenCodeError> {
        let Some(connection) = self.open()? else {
            return Ok(Vec::new());
        };
        query_user_messages(
            &connection,
            "select message.session_id, message.time_created, \
             coalesce(json_extract(message.data, '$.text'), '') \
             from session_message message \
             left join session_v2 session on session.id = message.session_id \
             where message.type = 'user' and message.time_created >= ?1 \
             and session.parent_id is null \
             and message.seq > (select min(opening.seq) from session_message opening \
                                where opening.session_id = message.session_id \
                                and opening.type = 'user') \
             order by message.time_created, message.seq",
            params![since.as_millisecond()],
        )
    }

    /// Returns the session's user, assistant and compaction rows, and
    /// its direct subagents' assistant rows, or `None` when `session_v2`
    /// lacks the session.
    fn read_transcript(&self, session: &str) -> Result<Option<Transcript>, OpenCodeError> {
        let Some(connection) = self.open()? else {
            return Ok(None);
        };
        let title: Option<Option<String>> = connection
            .query_row(
                "select title from session_v2 where id = ?1",
                [session],
                |row| row.get(0),
            )
            .optional()
            .map_err(OpenCodeError::Database)?;
        let Some(title) = title else {
            return Ok(None);
        };
        let mut statement = connection
            .prepare(
                "select type, seq, time_created, data from session_message \
                 where session_id = ?1 order by seq",
            )
            .map_err(OpenCodeError::Database)?;
        let rows = statement
            .query_map([session], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(OpenCodeError::Database)?;
        let mut entries = Vec::new();
        for row in rows {
            let (kind, seq, at_ms, data) = row.map_err(OpenCodeError::Database)?;
            let data = parse_row_data(&data)?;
            entries.push(match kind.as_str() {
                "user" => TranscriptEntry::User {
                    seq,
                    at_ms,
                    text: data["text"].as_str().unwrap_or_default().to_owned(),
                },
                "assistant" => TranscriptEntry::Reply {
                    seq,
                    at_ms,
                    usage: read_step_usage(&data),
                    tools: list_tool_calls(&data),
                },
                "compaction" => TranscriptEntry::Compaction {
                    seq,
                    at_ms,
                    reason: data["reason"].as_str().map(str::to_owned),
                },
                _ => continue,
            });
        }
        Ok(Some(Transcript {
            title,
            entries,
            subagents: read_subagents(&connection, session)?,
        }))
    }

    /// Returns the assistant rows saved at or after `start` and before
    /// `end` in every session, oldest first, subagents included. A
    /// forked session starts with copies of its parent's rows, which
    /// keep their old times, so rows older than the fork are skipped.
    fn list_steps_between(
        &self,
        start: Timestamp,
        end: Timestamp,
    ) -> Result<Vec<SessionStep>, OpenCodeError> {
        let Some(connection) = self.open()? else {
            return Ok(Vec::new());
        };
        let mut statement = connection
            .prepare(
                "select message.session_id, session.title, message.time_created, message.data \
                 from session_message message \
                 left join session_v2 session on session.id = message.session_id \
                 where message.type = 'assistant' \
                 and message.time_created >= ?1 and message.time_created < ?2 \
                 and (session.fork_session_id is null \
                      or message.time_created >= session.time_created) \
                 order by message.time_created, message.seq",
            )
            .map_err(OpenCodeError::Database)?;
        let rows = statement
            .query_map(
                params![start.as_millisecond(), end.as_millisecond()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .map_err(OpenCodeError::Database)?;
        let mut steps = Vec::new();
        for row in rows {
            let (session, title, at_ms, data) = row.map_err(OpenCodeError::Database)?;
            steps.push(SessionStep {
                session,
                title,
                at_ms,
                usage: read_step_usage(&parse_row_data(&data)?),
            });
        }
        Ok(steps)
    }

    /// Opens the database read-only, or returns `None` when this machine
    /// has none.
    fn open(&self) -> Result<Option<Connection>, OpenCodeError> {
        if !self.path.exists() {
            return Ok(None);
        }
        Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map(Some)
            .map_err(OpenCodeError::Database)
    }
}

/// Runs `query`, whose rows hold a session ID, a time in milliseconds
/// and a text, and returns the rows as messages.
fn query_user_messages(
    connection: &Connection,
    query: &str,
    query_params: impl rusqlite::Params,
) -> Result<Vec<UserMessage>, OpenCodeError> {
    let mut statement = connection.prepare(query).map_err(OpenCodeError::Database)?;
    let rows = statement
        .query_map(query_params, |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(OpenCodeError::Database)?;
    let mut messages = Vec::new();
    for row in rows {
        let (session, created_ms, text) = row.map_err(OpenCodeError::Database)?;
        let at = Timestamp::from_millisecond(created_ms).map_err(|error| {
            OpenCodeError::BadRow(format!("an OpenCode message has a bad time: {error}"))
        })?;
        messages.push(UserMessage { session, at, text });
    }
    Ok(messages)
}

/// Returns each direct subagent of `session` with its assistant rows,
/// in subagent ID order. A subagent with no reply yet has none.
fn read_subagents(connection: &Connection, session: &str) -> Result<Vec<Subagent>, OpenCodeError> {
    let mut statement = connection
        .prepare(
            "select session.id, session.title, message.data from session_v2 session \
             left join session_message message \
             on message.session_id = session.id and message.type = 'assistant' \
             where session.parent_id = ?1 order by session.id, message.seq",
        )
        .map_err(OpenCodeError::Database)?;
    let rows = statement
        .query_map([session], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .map_err(OpenCodeError::Database)?;
    let mut subagents: Vec<Subagent> = Vec::new();
    for row in rows {
        let (id, title, data) = row.map_err(OpenCodeError::Database)?;
        if subagents.last().is_none_or(|last| last.id != id) {
            subagents.push(Subagent {
                id,
                title,
                replies: Vec::new(),
            });
        }
        if let (Some(data), Some(subagent)) = (data, subagents.last_mut()) {
            subagent
                .replies
                .push(read_step_usage(&parse_row_data(&data)?));
        }
    }
    Ok(subagents)
}

/// Reads an assistant row's model and tokens, with reasoning apart
/// from output.
fn read_step_usage(reply: &Value) -> StepUsage {
    let read_name = |pointer| {
        let name = reply.pointer(pointer).and_then(Value::as_str);
        name.unwrap_or("?").to_owned()
    };
    let read_count = |pointer| reply.pointer(pointer).and_then(Value::as_u64).unwrap_or(0);
    StepUsage {
        provider: read_name("/model/providerID"),
        model: read_name("/model/id"),
        tokens: TokenCounts {
            input: read_count("/tokens/input"),
            output: read_count("/tokens/output"),
            reasoning: read_count("/tokens/reasoning"),
            cache_read: read_count("/tokens/cache/read"),
            cache_write: read_count("/tokens/cache/write"),
        },
    }
}

/// Returns the tool parts of an assistant row, each with its input and
/// its output's text parts joined. A failed call has no output, so its
/// error message stands in, such as `{"type": "tool.execution",
/// "message": "Search path does not exist"}`'s message.
fn list_tool_calls(reply: &Value) -> Vec<ToolCall> {
    let Some(parts) = reply["content"].as_array() else {
        return Vec::new();
    };
    parts
        .iter()
        .filter(|part| part["type"] == "tool")
        .map(|part| {
            let state = &part["state"];
            let is_error = state["status"] == "error";
            let output = if is_error {
                let error = &state["error"];
                error
                    .as_str()
                    .or(error["message"].as_str())
                    .unwrap_or_default()
                    .to_owned()
            } else {
                state["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|output| output["text"].as_str())
                    .collect()
            };
            ToolCall {
                name: part["name"].as_str().unwrap_or("?").to_owned(),
                input: state["input"].clone(),
                output,
                is_error,
            }
        })
        .collect()
}

/// Reads one row's `data` column, which OpenCode stores as JSON.
fn parse_row_data(data: &str) -> Result<Value, OpenCodeError> {
    serde_json::from_str(data)
        .map_err(|error| OpenCodeError::BadRow(format!("an OpenCode message is not JSON: {error}")))
}

/// Returns the newest step's context that was not zero and did not
/// come right after a zero step. The claude-code provider logs some
/// steps as zero and adds them to the next one.
fn count_trusted_context(steps: impl IntoIterator<Item = TokenStep>) -> Option<u64> {
    let mut context = None;
    let mut after_zero = false;
    for step in steps {
        let size = step.input + step.cache_read + step.cache_write;
        if size > 0 && !after_zero {
            context = Some(size);
        }
        after_zero = size == 0;
    }
    context
}

/// A newest `idle` row gives finished for a succeeded outcome and
/// stopped for any other, even a fresh one. Other rows give working
/// while a tool part runs or they changed in the last 2 minutes, and
/// stopped otherwise. An unfinished step alone is not working,
/// because a killed session keeps one forever. A long quiet time
/// alone is not stopped, because a parent waiting on a subagent
/// changes nothing for minutes while its tool part runs.
fn judge_activity(newest: &MessageRow, now_ms: i64) -> ActivityWord {
    if newest.kind == "idle" {
        return if newest.data["outcome"] == "succeeded" {
            ActivityWord::Done
        } else {
            ActivityWord::Stopped
        };
    }
    let tool_runs = newest.kind == "assistant"
        && newest.data["content"].as_array().is_some_and(|parts| {
            parts
                .iter()
                .any(|part| part["state"]["status"] == "running")
        });
    if tool_runs || now_ms - newest.updated_ms < QUIET_MS {
        ActivityWord::Working
    } else {
        ActivityWord::Stopped
    }
}

/// Returns the name of the last tool part in the newest assistant row
/// that has one, or `-` for a tool part without a name.
fn find_last_tool(rows: &[MessageRow]) -> Option<String> {
    rows.iter()
        .filter(|row| row.kind == "assistant")
        .find_map(|row| {
            let parts = row.data["content"].as_array()?;
            parts.iter().rev().find(|part| part["type"] == "tool")
        })
        .map(|tool| tool["name"].as_str().unwrap_or("-").to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The hub's context ends every `run_next` line and decides when it
    /// hands off. A step that follows a zero step holds two steps' tokens,
    /// so counting it shows about twice the real context and makes the
    /// hub hand off far too early.
    #[test]
    fn count_trusted_context_skips_zero_and_next() {
        let make_step = |input, cache_read, cache_write| TokenStep {
            input,
            cache_read,
            cache_write,
        };
        let cases = [
            ("no-steps", vec![], None),
            (
                "newest-counts",
                vec![make_step(10, 100_000, 7_000), make_step(20, 110_000, 0)],
                Some(110_020),
            ),
            (
                "zero-and-next-skipped",
                vec![
                    make_step(10, 100_000, 7_000),
                    make_step(0, 0, 0),
                    make_step(0, 217_700, 0),
                ],
                Some(107_010),
            ),
        ];

        for (case_name, steps, expected) in cases {
            assert_eq!(count_trusted_context(steps), expected, "{case_name}");
        }
    }

    /// The hub runs `hub alive` before it tells the user a session
    /// died. A session killed mid-step keeps an unfinished step forever.
    /// A parent waiting on a subagent changes nothing for minutes. So
    /// neither the unfinished step nor the quiet time decides the
    /// answer by itself.
    #[test]
    fn judge_activity_follows_newest_message() {
        let now_ms = 1_000_000_000;
        let ten_minutes_ago = now_ms - 10 * 60 * 1000;
        let cases = [
            (
                "turn-succeeded",
                "idle",
                ten_minutes_ago,
                json!({"outcome": "succeeded"}),
                ActivityWord::Done,
            ),
            (
                "turn-interrupted",
                "idle",
                now_ms,
                json!({"outcome": "interrupted"}),
                ActivityWord::Stopped,
            ),
            (
                "quiet-tool-running",
                "assistant",
                ten_minutes_ago,
                json!({"content": [{"type": "tool", "name": "subagent", "state": {"status": "running"}}]}),
                ActivityWord::Working,
            ),
            (
                "recent-message",
                "user",
                now_ms,
                json!({}),
                ActivityWord::Working,
            ),
            (
                "quiet-unfinished-step",
                "assistant",
                ten_minutes_ago,
                json!({"content": [{"type": "text"}]}),
                ActivityWord::Stopped,
            ),
        ];

        for (case_name, kind, updated_ms, data, expected) in cases {
            let newest = MessageRow {
                kind: kind.to_owned(),
                updated_ms,
                data,
            };

            assert_eq!(judge_activity(&newest, now_ms), expected, "{case_name}");
        }
    }
}
