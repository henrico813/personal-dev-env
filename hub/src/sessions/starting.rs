//! Starts a todo card's worker with no handoff written by hand. Read
//! `run_start` first.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use jiff::Zoned;
use serde::Deserialize;

use super::launching::{LaunchMode, LaunchRequest, WorkerStart, launch_with_source};
use crate::board::card_state::{CardFacts, Readiness, derive_card_state};
use crate::external::cards::{CardKey, CardNote, ListedCard, Stage};
use crate::shared::Outcome;
use crate::shared::events::StartSource;
use crate::shared::run_folder::RunFolder;
use crate::shared::{AgentName, HubError, Tools};

/// What the started worker does with its card, from `--role`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Role {
    /// Builds the card and opens its pull request
    Impl,
    /// Writes the card's plan and builds nothing
    Plan,
}

impl Role {
    /// Returns the role's word in the worker's name and in the
    /// handoff's file name, such as `impl`.
    fn as_str(self) -> &'static str {
        match self {
            Role::Impl => "impl",
            Role::Plan => "plan",
        }
    }
}

/// What `run_start` does with its card, from the command line.
pub struct StartOptions {
    pub role: Role,
    /// The worker's model and effort. `None` asks the routing script.
    pub model: Option<String>,
    /// Prints the handoff, and moves no card, writes no handoff and
    /// starts no worker.
    pub dry_run: bool,
    /// With `dry_run`, prints the handoff's path and the model as one
    /// line of JSON instead of the handoff. This asks the routing
    /// script when `model` is `None`.
    pub json: bool,
}

/// One project's row of `hub-projects.toml`, such as `[project.Demo]`.
/// The user writes the file. Only `hub goals add` and `remove` change
/// it, and only a row's `goals`. Its `repo` is the folder the worker
/// opens in, as the absolute path of a folder that exists.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectRow {
    pub repo: PathBuf,
    /// The branch a pull request targets, or empty when the row names
    /// none.
    #[serde(default)]
    pub default_branch: String,
    /// Text the handoff of each of the project's cards holds.
    #[serde(default)]
    pub extra_instructions: String,
    /// The project's design docs and roadmaps, which the handoff lists.
    /// `hub groom` reads each one whole, refuses a project named with
    /// `--project` that has none, and leaves it out of a run with no
    /// project.
    #[serde(default)]
    pub goals: Vec<PathBuf>,
}

/// What `hub-projects.toml` holds, one table for each project.
#[derive(Deserialize)]
struct ProjectsFile {
    #[serde(default)]
    project: BTreeMap<String, ProjectRow>,
}

/// The line the routing script prints, of which only the model is read.
#[derive(Deserialize)]
struct RoutedModel {
    model: String,
}

/// Starts the worker of a todo card from a handoff it writes, at
/// `handoffs/YYYYMMDD-<key>-<role>.md` in the state folder. A dry run
/// prints the handoff, or its path and the model with `json`, and
/// moves no card, writes no handoff and starts no worker.
///
/// # Errors
///
/// `HubError::NotDone`, before the card moves or a worker starts,
/// for a card that `card list` lacks and for the first rule the
/// card breaks, in the order todo, criteria, `depends_on`, paused,
/// project row. The same error for a key too long for a worker's
/// name and for a handoff file that holds other text.
/// `HubError::File` for a projects file, routing script or handoff
/// file that fails. After the handoff is written, every error of
/// `run_launch`, where a `HubError::PartlyDone` starts with
/// `wrote PATH for MODEL`.
pub fn run_start(
    tools: &Tools<'_>,
    run: &RunFolder,
    key: &CardKey,
    options: &StartOptions,
    now: &Zoned,
) -> Result<Outcome, HubError> {
    let cards = tools.cards.list_cards()?;
    let Some(listed) = cards.iter().find(|card| card.key == *key) else {
        return Err(HubError::NotDone(format!("no card {}", key.as_str())));
    };
    if let Some(refusal) = find_broken_rule(&cards, listed) {
        return Err(HubError::NotDone(refusal));
    }
    let note = tools.cards.read_card(key)?;
    // A new handoff would drop what the paused session left.
    if let Some(handoff) = &note.paused_handoff {
        return Err(HubError::NotDone(format!(
            "{} paused; handoff {handoff}: start it from that handoff with hub launch",
            key.as_str()
        )));
    }
    let Some(row) = read_project_row(tools.projects_file, &listed.project)? else {
        return Err(HubError::NotDone(format!(
            "{} project not mapped: add [project.{}] to {}",
            key.as_str(),
            format_table_key(&listed.project),
            tools.projects_file.display()
        )));
    };
    let role = options.role.as_str();
    let name: AgentName = format!("{}-{role}", key.to_lowercase())
        .parse()
        .map_err(HubError::NotDone)?;
    let text = render_handoff(key, &note, &row, options.role);
    let date = now.strftime("%Y%m%d");
    let file_name = format!("{date}-{}-{role}.md", key.to_lowercase());
    let handoff = tools.state_folder.join("handoffs").join(file_name);
    let is_plain_dry_run = options.dry_run && !options.json;
    if is_plain_dry_run {
        let lines = text.lines().map(str::to_owned).collect();
        return Ok(Outcome { lines });
    }
    // The script calls a model and can take a minute, so it runs only
    // once its answer is used.
    let model = match &options.model {
        Some(model) => model.clone(),
        None => ask_route_script(tools, choose_job_kind(options.role), "opencode-cli")?,
    };
    if options.dry_run {
        let path = handoff.display().to_string();
        let line = serde_json::json!({"handoff": path, "model": model}).to_string();
        return Ok(Outcome { lines: vec![line] });
    }

    write_handoff(key, &handoff, &text)?;
    let wrote = format!("wrote {}", handoff.display());
    let request = LaunchRequest {
        name,
        handoff,
        mode: LaunchMode::Worker {
            start: WorkerStart::OpenCode {
                model: model.clone(),
            },
            workspace: None,
        },
        cwd: row.repo,
    };
    let launched = launch_with_source(tools, run, &request, now, StartSource::Start);
    let mut outcome = launched.map_err(|error| match error {
        // The card is no longer todo, so no second start can print
        // the path and the model that finishing by hand needs.
        HubError::PartlyDone { done, error } => HubError::PartlyDone {
            done: format!("{wrote} for {model}, {done}"),
            error,
        },
        other => other,
    })?;
    outcome.lines.insert(0, wrote);
    Ok(outcome)
}

/// Returns the refusal line for the first rule the card breaks, in
/// the order todo, criteria, `depends_on`, or `None` when it breaks
/// none. `run_start` checks paused and the project row after it.
/// `cards` is every card, done and dropped ones included, which
/// tells an unfinished `depends_on` card from a done one.
fn find_broken_rule(cards: &[ListedCard], listed: &ListedCard) -> Option<String> {
    let key = listed.key.as_str();
    if listed.stage != Stage::Todo {
        let stage = listed.stage.as_str();
        return Some(format!("{key} not todo ({stage}): only a todo card starts"));
    }
    if !listed.has_criteria {
        return Some(format!(
            "{key} no criteria: add a checkbox under Acceptance Criteria"
        ));
    }
    let all_keys: BTreeSet<CardKey> = cards.iter().map(|card| card.key.clone()).collect();
    let list_keys_in = |stage: Stage| -> BTreeSet<CardKey> {
        let in_stage = cards.iter().filter(|card| card.stage == stage);
        in_stage.map(|card| card.key.clone()).collect()
    };
    let done_keys = list_keys_in(Stage::Done);
    let dropped_keys = list_keys_in(Stage::Dropped);
    // The board's own rule decides the dependency, so the board and
    // this command never disagree on which card waits.
    let state = derive_card_state(&CardFacts {
        listed,
        note: None,
        note_read_failed: false,
        workers: &[],
        requests: &[],
        pull_request: None,
        merge_tree: None,
        run_stall: None,
        all_keys: &all_keys,
        done_keys: &done_keys,
        dropped_keys: &dropped_keys,
    });
    match state.readiness {
        Readiness::WaitingOn(dependency) => Some(format!(
            "{key} waits on {dependency}: finish {dependency} or take it out of depends_on"
        )),
        // This match has no catch-all arm, so a new value fails the build
        // until an arm here says whether it refuses the start.
        Readiness::Ready
        | Readiness::NeedsCriteria
        | Readiness::InProgress
        | Readiness::InReview
        | Readiness::BlockedExternal => None,
    }
}

/// Returns `name` as it is written in a TOML table header, such as
/// `"Dev Env"`. A name of only ASCII letters, digits, `_` and `-` needs
/// no quotes, and any other name pasted bare would fail the whole file.
pub(crate) fn format_table_key(name: &str) -> String {
    let is_bare_char = |letter: char| letter.is_ascii_alphanumeric() || "_-".contains(letter);
    let is_bare_key = !name.is_empty() && name.chars().all(is_bare_char);
    if is_bare_key {
        return name.to_owned();
    }
    let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

/// One row's name and its `goals`, as `list_project_goals` returns them.
pub(crate) struct ProjectGoals {
    pub name: String,
    pub goals: Vec<PathBuf>,
}

/// Returns each row's name and `goals`, in name order, or `None` when
/// the file is missing.
///
/// # Errors
///
/// `HubError::File` for a file that cannot be read or does not parse.
pub(crate) fn list_project_goals(file: &Path) -> Result<Option<Vec<ProjectGoals>>, HubError> {
    let Some(parsed) = read_projects_file(file)? else {
        return Ok(None);
    };
    let rows = parsed.project.into_iter();
    let listed = rows.map(|(name, row)| ProjectGoals {
        name,
        goals: row.goals,
    });
    Ok(Some(listed.collect()))
}

/// Returns the names of the rows in the projects file whose `goals`
/// lists a note, in name order. A missing file lists none.
///
/// # Errors
///
/// `HubError::File` for a file that cannot be read or does not parse.
pub(crate) fn list_projects_with_goals(file: &Path) -> Result<Vec<String>, HubError> {
    let rows = list_project_goals(file)?.unwrap_or_default();
    let with_goals = rows.into_iter().filter(|row| !row.goals.is_empty());
    Ok(with_goals.map(|row| row.name).collect())
}

/// Returns the row of `project` in the projects file, or `None` when
/// the file or the row is missing.
///
/// # Errors
///
/// `HubError::File` for a file that does not parse and for a row whose
/// `repo` is not the absolute path of a folder that exists.
pub(crate) fn read_project_row(file: &Path, project: &str) -> Result<Option<ProjectRow>, HubError> {
    let make_error = |source: io::Error| HubError::File {
        path: file.to_owned(),
        source,
    };
    let Some(mut parsed) = read_projects_file(file)? else {
        return Ok(None);
    };
    let Some(row) = parsed.project.remove(project) else {
        return Ok(None);
    };
    // A path such as `~/demo`, or one with a typing mistake, would
    // start the worker in a folder that does not exist, after the card
    // had moved to active.
    let make_repo_error = |why: String| make_error(io::Error::new(io::ErrorKind::InvalidData, why));
    if !row.repo.is_absolute() {
        let why = format!("[project.{project}] repo must be an absolute path");
        return Err(make_repo_error(why));
    }
    if !row.repo.is_dir() {
        let repo = row.repo.display();
        let why = format!("[project.{project}] repo {repo} is not a folder");
        return Err(make_repo_error(why));
    }
    Ok(Some(row))
}

/// Returns the name of the first row, in name order, whose `repo` is
/// the folder `repo`, or `None` when the file or such a row is
/// missing. It skips a row whose `repo` is relative, which
/// `read_project_row` refuses, so that row never hides another
/// project's row. A relative `repo` would resolve against the folder
/// `hub` runs in.
///
/// # Errors
///
/// `HubError::File` for a file that cannot be read or does not parse.
pub(crate) fn find_project_by_repo(file: &Path, repo: &Path) -> Result<Option<String>, HubError> {
    let Some(parsed) = read_projects_file(file)? else {
        return Ok(None);
    };
    // A row may name its folder through a symbolic link, and git
    // prints the real path.
    let resolve_links = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let wanted_repo = resolve_links(repo);
    for (name, row) in parsed.project {
        if !row.repo.is_absolute() {
            continue;
        }
        let row_repo = resolve_links(&row.repo);
        let is_same_repo = row_repo == wanted_repo;
        if is_same_repo {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

/// Returns every row of the projects file, or `None` when the file is
/// missing. It checks no row's `repo`.
fn read_projects_file(file: &Path) -> Result<Option<ProjectsFile>, HubError> {
    let make_error = |source: io::Error| HubError::File {
        path: file.to_owned(),
        source,
    };
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(make_error(error)),
    };
    let parsed = toml::from_str(&text)
        .map_err(|error| make_error(io::Error::new(io::ErrorKind::InvalidData, error)))?;
    Ok(Some(parsed))
}

/// Returns the job kind the routing script is asked for, such as
/// `plan-write`. This is the one table that ties a role to a job kind.
fn choose_job_kind(role: Role) -> &'static str {
    match role {
        Role::Impl => "orchestrator",
        Role::Plan => "plan-write",
    }
}

/// Returns the model the routing script prints for a job kind and a
/// `--start` value, such as `demo/model#high` for `opencode-cli` or
/// `claude-opus-5-5-low` for `agy-cli`. A script that finds no model
/// fails with its own message, which names each model it skipped.
pub(crate) fn ask_route_script(
    tools: &Tools<'_>,
    kind: &str,
    start: &str,
) -> Result<String, HubError> {
    let script = tools.route_script;
    let make_error = |source: io::Error| HubError::File {
        path: script.script.clone(),
        source,
    };
    let output = Command::new(&script.program)
        .arg(&script.script)
        .args([kind, "--start", start])
        .output()
        .map_err(&make_error)?;
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(make_error(io::Error::other(why)));
    }
    let routed: RoutedModel =
        serde_json::from_slice(&output.stdout).map_err(|error| make_error(error.into()))?;
    Ok(routed.model)
}

/// Returns the handoff's text from the card and its project's row. It
/// holds no date, model or run folder, so the same card and row always
/// give the same text.
fn render_handoff(key: &CardKey, note: &CardNote, row: &ProjectRow, role: Role) -> String {
    let key = key.as_str();
    let task = match role {
        Role::Impl => {
            "Build this card until each acceptance criterion holds, and open its pull request."
        }
        Role::Plan => {
            "Write this card's implementation plan and link it to the card. Build nothing."
        }
    };
    let mut project = vec![
        format!("- Project: {}", note.project),
        format!("- Repository: {}", row.repo.display()),
    ];
    if !row.default_branch.is_empty() {
        project.push(format!("- Default branch: {}", row.default_branch));
    }
    let goals = row.goals.iter();
    project.extend(goals.map(|goal| format!("- Design doc or roadmap: {}", goal.display())));
    if !row.extra_instructions.is_empty() {
        project.push(String::new());
        project.push(row.extra_instructions.trim().to_owned());
    }
    let plans: Vec<String> = note.plans.iter().map(|plan| format!("- {plan}")).collect();
    format!(
        "# Handoff: {key} {title}\n\
         \n\
         You are a new session, the worker of card {key}. `hub start` wrote this handoff from \
         the card. Read the card with `card show {key}` first; the card wins where this file \
         differs.\n\
         \n\
         {task}\n\
         \n\
         ## The project\n\
         \n\
         {project}\n\
         \n\
         ## Context\n\
         \n\
         {context}\n\
         \n\
         ## Acceptance Criteria\n\
         \n\
         {criteria}\n\
         \n\
         ## Decisions\n\
         \n\
         {decisions}\n\
         \n\
         ## Linked plans\n\
         \n\
         {plans}\n\
         \n\
         ## Coordination\n\
         \n\
         - You report only to the hub that started you. Write each question, blocker or \
         finished work to a file, run `hub report <file>`, then end your turn. The command \
         finds the run folder and your agent name itself. Never prompt the hub.\n\
         - For text of 15 lines or more that the user should read or approve (a plan, diff, \
         PR text, card, design doc or research note), add it to `/artifacts` with \
         `hub artifacts add <file>` (or pipe text to `hub artifacts add - --title \"<title>\"`), \
         then name its title and file path in your `hub report`. Keep text under 15 lines \
         inline in your report instead, quoting every changed line in `>` lines for approval.\n\
         - Before you go idle on something only the user can settle, file your own wait: \
         `hub ask {key} <file>` for a question the card can hold, else `hub ask --session` or \
         `hub flag --why`. While the user is away, `hub ask` makes a question with one \
         recommended choice a pick, and you go on with that choice. For a question about a \
         merge, an approval, a delete, a secret or sign-in, a data-shape change or a rule \
         change, run `hub ask --wait <reason> {key} <file>` instead, with the reason `merge`, \
         `approval`, `delete`, `secret`, `data-shape` or `rule`, so it waits.\n\
         - Never use an interactive question tool. A message that starts with `hub: ` comes \
         from the hub; any other message in your pane comes from the user, and you report \
         what the user decides there to the hub at once.\n\
         - Send a pull request edit request only after the hub says the user reviewed it, and \
         a merge request only after the hub says the user asked to merge it.\n\
         - Never close your own tab. Before your card is done, check that you hold nothing \
         unsaved.\n",
        title = note.title,
        project = project.join("\n"),
        context = fill_empty_section(&note.context),
        criteria = fill_empty_section(&note.acceptance_criteria),
        decisions = fill_empty_section(&note.decisions),
        plans = fill_empty_section(&plans.join("\n")),
    )
}

/// Returns `text`, or `None.` for an empty section, so each heading of
/// the handoff has a body.
fn fill_empty_section(text: &str) -> &str {
    if text.is_empty() { "None." } else { text }
}

/// Writes the handoff's text to a new file at `path`, making its
/// folder first, and never replaces a file. A handoff written by hand
/// can have the same name, and it holds results kept nowhere else.
///
/// # Errors
///
/// `HubError::NotDone` when a file at `path` holds other text. A file
/// that already holds `text` is kept and is no error.
fn write_handoff(key: &CardKey, path: &Path, text: &str) -> Result<(), HubError> {
    let make_error = |source: io::Error| HubError::File {
        path: path.to_owned(),
        source,
    };
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(&make_error)?;
    }
    let mut file = match fs::File::create_new(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let existing = fs::read(path).map_err(&make_error)?;
            if existing == text.as_bytes() {
                return Ok(());
            }
            return Err(HubError::NotDone(format!(
                "{} handoff exists: move {} away or start with hub launch",
                key.as_str(),
                path.display()
            )));
        }
        Err(error) => return Err(make_error(error)),
    };
    file.write_all(text.as_bytes()).map_err(&make_error)
}
