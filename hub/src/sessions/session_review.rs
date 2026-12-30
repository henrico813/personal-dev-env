//! Writes the handoff for an old hub's session review. It writes it
//! when a new hub takes over, and starts the reviewer once the old
//! hub's tab has closed. Read `start_due_review` first, then
//! `write_review_handoff`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use jiff::Zoned;
use jiff::civil::Date;

use super::hub_names;
use super::starting_values::{
    SessionPlace, make_handoff_prompt, make_session_title, read_handoff_topic, start_session,
};
use crate::decisions::rules;
use crate::external::herdr::Agent;
use crate::external::programs::{Role, SessionRef, StartRequest, opencode};
use crate::shared::events::{self, Event, EventKind, Memory};
use crate::shared::run_folder::{RunFolder, split_model_effort};
use crate::shared::{HubError, Tools};

/// The effort a session review runs at, whatever the hub's own effort.
const REVIEW_EFFORT: &str = "high";

/// What `start_due_review` did, for the line `run_next` prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReviewStart {
    Started {
        old: String,
        reviewer: String,
    },
    Failed {
        old: String,
        review: PathBuf,
        reason: String,
    },
}

/// Starts the session review of an old hub once its tab has closed,
/// and returns what happened. Returns `None` when no review is due,
/// outside Herdr, and when the review already runs, as when the hub
/// started it by hand. Only that last case is recorded here. `run_next`
/// records a start or a failure when it prints the line, so a lost
/// line means one more try. `agents` are the running agents `run_next`
/// listed.
///
/// # Errors
///
/// `HubError::File` when the event log cannot be written. A failed
/// start is `ReviewStart::Failed`, not an error.
pub(crate) fn start_due_review(
    tools: &Tools<'_>,
    run: &RunFolder,
    memory: &Memory,
    agents: &[Agent],
    cwd: &Path,
    now: &Zoned,
) -> Result<Option<ReviewStart>, HubError> {
    let Some(own_pane) = tools.own_pane else {
        return Ok(None);
    };
    let is_live = |name: &str| agents.iter().any(|agent| agent.name == name);
    // The review's handoff tells the reviewer the old hub's tab is
    // closed, so the review waits for that.
    let Some((old, review)) = memory.reviews_due.iter().find(|(old, _)| !is_live(old)) else {
        return Ok(None);
    };
    let reviewer = hub_names::name_reviewer(old);
    if is_live(&reviewer) {
        let started = Event {
            at: now.timestamp(),
            kind: EventKind::ReviewStarted {
                old: old.clone(),
                reviewer,
            },
        };
        events::append_event(run, &started)?;
        return Ok(None);
    }
    let start = match start_review(tools, run, own_pane, &reviewer, review, cwd, now.date()) {
        Ok(()) => ReviewStart::Started {
            old: old.clone(),
            reviewer,
        },
        Err(error) => ReviewStart::Failed {
            old: old.clone(),
            review: review.clone(),
            reason: error.to_string(),
        },
    };
    Ok(Some(start))
}

/// Starts `reviewer` in a new tab of the hub's own workspace, on the
/// model of the live `--model` rule at `REVIEW_EFFORT`, and gives it the
/// `review` handoff.
fn start_review(
    tools: &Tools<'_>,
    run: &RunFolder,
    own_pane: &str,
    reviewer: &str,
    review: &Path,
    cwd: &Path,
    today: Date,
) -> Result<(), HubError> {
    let rules_model = rules::read_rules_model(run, tools, today)?;
    let (base, _) = split_model_effort(&rules_model);
    let request = StartRequest {
        role: Role::Worker,
        model: format!("{base}#{REVIEW_EFFORT}"),
        title: make_session_title(reviewer, &read_handoff_topic(review)),
    };
    let hub = tools.herdr.get_agent(own_pane)?;
    let place = SessionPlace::Tab {
        workspace_id: hub.workspace_id,
    };
    start_session(
        tools,
        // Reviews start as workers, and workers always run OpenCode.
        opencode::PROGRAM,
        &place,
        reviewer,
        &request,
        run,
        cwd,
    )?;
    tools.herdr.prompt(reviewer, &make_handoff_prompt(review))?;
    Ok(())
}

/// Writes the handoff for the session review of the old hub and
/// returns its path. Replaces a file of the same name. The handoff
/// names the session's program too, since an ID's shape cannot always
/// tell it.
pub(crate) fn write_review_handoff(
    state_folder: &Path,
    run: &RunFolder,
    old: &Agent,
    session: &SessionRef,
    new: &str,
    today: Date,
) -> Result<PathBuf, HubError> {
    let handoffs = state_folder.join("handoffs");
    let reviews = state_folder.join("session-reviews");
    let day = today.strftime("%Y%m%d").to_string();
    let reviewer = hub_names::name_reviewer(&old.name);
    let previous = match find_newest_review(&reviews) {
        Some(path) => format!(
            r#"
The newest earlier review is `{path}`. Read it so you do not repeat
its proposals, and say when `{old}` repeated a mistake it named.
"#,
            path = path.display(),
            old = old.name,
        ),
        None => String::new(),
    };
    let text = format!(
        r#"# Handoff: session review of the hub {old}

You are a new session, agent `{reviewer}`, started by the hub
`{new}`. Review the hub session `{old}`, which ran the hub in Herdr
workspace `{workspace}` and handed off to `{new}` on {date}. Its
session ID is `{session}`. Its tab is closed; do not look for it in
Herdr.

Load `session-review` now.

## The session to review

Follow `session-review` with `--session {session} --program {program}`.
The hub's run
folder `{run}` holds `notes.md` (a dated log) and `rules.md` (the
user's standing decisions).
{previous}
## Your work

Follow `session-review`: collect the session's numbers, give at most
three proposals, list lessons as a pick list, and say what local
models could do. Also judge the autonomous workflow in its own
section:

- what ran without the user
- what still needed the user, and whether it had to
- mistakes made without the user, and how the user would have caught
  them
- proposals that cut both the user's load and those mistakes

Save the review as `{review}`, have it checked by one fresh subagent
as the skill says, then report in the skill's output format.

## Coordination

- Read: the session through `session-review`'s script, the run
  folder, the handoffs folder `{handoffs}`, the session-reviews
  folder `{reviews}`, and skills (read only).
- Edit: only `{review}` and your report `{report}`.
- Never edit skills, lessons, memories, rules files, cards or the run
  folder; the user picks what to apply.
- Never read or repeat a card or session the hub's handoffs mark as
  private.
- Report only to the hub `{new}`: write your report (replace its old
  text), then end your turn. Put questions there too. Never prompt the
  hub. Never use an interactive question tool, since Herdr then
  rejects every message to you.
- When the hub says the work is done, close your own tab with
  `herdr tab close <tab>`, where `<tab>` is `.result.agent.tab_id`
  from `herdr agent get "$HERDR_PANE_ID"`.

## Rules

No emojis; never the words "canonical" or "contract". Never report
dollars. Never print secret values.
"#,
        old = old.name,
        new = new,
        workspace = old.workspace_id,
        date = today,
        session = session.id,
        program = session.program.to_saved_name(),
        run = run.path().display(),
        review = reviews.join(format!("{day}-{}.md", old.name)).display(),
        handoffs = handoffs.display(),
        reviews = reviews.display(),
        report = run.path().join(format!("report-{reviewer}.md")).display(),
    );
    let path = handoffs.join(format!("{day}-{}-review.md", old.name));
    fs::create_dir_all(&handoffs)
        .and_then(|()| fs::write(&path, text))
        .map_err(|source| HubError::File {
            path: path.clone(),
            source,
        })?;
    Ok(path)
}

/// Returns the most recently changed review in `reviews`, or `None`
/// when the folder holds none.
fn find_newest_review(reviews: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(reviews).ok()?;
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
        .max_by_key(|path| {
            fs::metadata(path)
                .and_then(|metadata| metadata.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH)
        })
}
