//! Holds the adapter of the tool `hub-auto-run`. `hub approval` runs it
//! when `hub auto approve` asks the user to start an auto run. Read
//! `prepare_run_request` first, which builds the card the user reads from
//! `run.md`, then `write_approved_run`, which writes `approved.md` after
//! the user's yes. Each refusal is a `String`, the text that `request`
//! prints.
//!
//! Neither step reads the board. pdev stops a prepare step after 15
//! seconds, the `prepareTimeout` of `pdev/internal/approval/execadapter.go`,
//! and `card list` can take longer. So `hub auto approve` checks the cards'
//! stages before it files the request.

use std::fs;
use std::path::Path;

use jiff::Zoned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{describe_approved_run, find_run_tier, list_run_card_lines, read_run_list};
use crate::decisions::adapters::{AdapterCall, CARD_WIDTH, RunFailure};
use crate::shared::run_folder::{APPROVED_FILE, RunFolder, write_file_whole};
use crate::shared::run_folder_search::{RUN_PREFIX, is_run_folder_in};

/// The tool name pdev finds this adapter by, which a registry file names.
pub(crate) const AUTO_RUN_TOOL: &str = "hub-auto-run";
/// The tool's one action, which `hub auto approve` files a run under.
pub(crate) const START_ACTION: &str = "start-auto-run";

/// The rows Herdr's popup has left for the preview under the subject. The
/// card has no `where` row, which leaves one row more than a rules card has.
const PREVIEW_ROWS: usize = 4;
/// Ends a preview row that was cut to fit `CARD_WIDTH`.
const CUT_MARK: &str = "...";

/// The request file that `hub auto approve` hands to `request`. The
/// prepare step saves it again as the payload, without `asked`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RunRequest {
    /// The whole text of `run.md`. The card shows it and the run step
    /// saves it.
    pub(crate) run_md: String,
    /// When hub made the ask. `request` finds a saved request by the file's
    /// bytes, so this time keeps a new ask from reading an older answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) asked: Option<String>,
}

/// A request that passed every check, with what the card shows of it.
struct CheckedRun {
    /// Every link in its path is resolved, so the write lands where the
    /// card's full text says.
    folder: RunFolder,
    run_md: String,
    number: u32,
    tier: &'static str,
    /// The key of each card under `## Run`.
    keys: Vec<String>,
    /// The card lines under `## Run`, without their `- `.
    card_lines: Vec<String>,
}

/// Checks a request and returns the payload and the approval card, which
/// both come from the text read here. It only reads files, and each `Err`
/// holds the refusal text that `request` prints.
pub(crate) fn prepare_run_request(call: &AdapterCall, runs_folder: &Path) -> Result<Value, String> {
    let checked = check_run_request(call, &call.input, runs_folder)?;
    let card = build_approval_card(&checked);
    let payload = RunRequest {
        run_md: checked.run_md,
        asked: None,
    };
    Ok(json!({"payload": payload, "card": card}))
}

/// Writes `approved.md` after every check of the prepare step passed
/// again. The file holds the time, the request's ID and the text of
/// `run.md` that the card showed. Returns the line the run step prints,
/// such as `approved run 2: 3 cards`. Every failure leaves the auto run's
/// folder as it was, so each is `unchanged`.
pub(crate) fn write_approved_run(
    call: &AdapterCall,
    runs_folder: &Path,
    now: &Zoned,
) -> Result<String, RunFailure> {
    let fail_unchanged = |reason: String| RunFailure {
        reason,
        unchanged: true,
    };
    let checked = check_run_request(call, &call.payload, runs_folder).map_err(fail_unchanged)?;
    let approved = format!(
        "# Auto run {} approved\n\nApproved: {}\nApproval request: {}\n\n{}",
        checked.number,
        now.strftime("%Y-%m-%d %H:%M"),
        call.request_id,
        checked.run_md
    );
    write_file_whole(&checked.folder.path().join(APPROVED_FILE), &approved)
        .map_err(|error| fail_unchanged(error.to_string()))?;
    Ok(describe_approved_run(&read_run_list(&checked.run_md)))
}

/// Checks one call of either step, and only reads files. In the prepare
/// step `body` is the request file, and in the run step the saved payload.
/// Each `Err` says what is wrong and ends with what the hub does next.
fn check_run_request(
    call: &AdapterCall,
    body: &Value,
    runs_folder: &Path,
) -> Result<CheckedRun, String> {
    if call.action != START_ACTION {
        return Err(format!(
            "the action is not {START_ACTION}. Run hub auto approve, which files the request."
        ));
    }
    let request: RunRequest = serde_json::from_value(body.clone()).map_err(|_| {
        "the request is not one JSON object with the text run_md. Run hub auto approve, \
         which writes the request."
            .to_owned()
    })?;
    let run = open_run_folder(&call.directory, runs_folder)?;
    let read_file = |name| {
        run.read_file_if_exists(name)
            .map_err(|error| error.to_string())
    };
    if read_file(APPROVED_FILE)?.is_some() {
        return Err(
            "the run is already approved, and approved.md holds its list. Start the run \
             from that file."
                .to_owned(),
        );
    }
    // The card shows the request's text, so `run.md` must still hold it.
    if read_file("run.md")?.as_deref() != Some(request.run_md.as_str()) {
        return Err(
            "run.md does not hold the text of the request. Run hub auto approve again, \
             which asks about run.md as it is now."
                .to_owned(),
        );
    }
    let list = read_run_list(&request.run_md);
    let Some(number) = list.number else {
        return Err(
            "run.md lacks its '# Auto run N' title. Write the title, then run hub auto \
             check."
                .to_owned(),
        );
    };
    let Some(tier) = find_run_tier(&request.run_md) else {
        return Err(
            "run.md lacks its run tier. Write a line such as 'Run tier: T1' under the \
             title, with T1, T2 or T3, then run hub auto check."
                .to_owned(),
        );
    };
    let card_lines = list_run_card_lines(&request.run_md);
    if card_lines.is_empty() {
        return Err(
            "run.md lists no card under '## Run'. List the cards, then run hub auto check."
                .to_owned(),
        );
    }
    Ok(CheckedRun {
        keys: list
            .run_keys()
            .iter()
            .map(|key| key.as_str().to_owned())
            .collect(),
        card_lines: card_lines.into_iter().map(str::to_owned).collect(),
        folder: run,
        run_md: request.run_md,
        number,
        tier,
    })
}

/// Returns the run folder at `directory` with every link in its path
/// resolved, so the run step writes to the folder the card's full text
/// names. It refuses a folder that is no `herdr-hub.*` folder right in
/// `runs_folder`.
fn open_run_folder(directory: &Path, runs_folder: &Path) -> Result<RunFolder, String> {
    // A link in the path of `runs_folder` is resolved too, as the folder's is.
    let runs_folder = fs::canonicalize(runs_folder).unwrap_or_else(|_| runs_folder.to_owned());
    let resolved = fs::canonicalize(directory).ok();
    let run_folder = resolved.filter(|path| is_run_folder_in(path, &runs_folder));
    let Some(run_folder) = run_folder else {
        return Err(format!(
            "{} is no run folder. Make the run's folder as {}/{RUN_PREFIX}XXXXXX, and pass \
             it to hub auto approve with --run.",
            directory.display(),
            runs_folder.display()
        ));
    };
    RunFolder::open(&run_folder).map_err(|error| error.to_string())
}

/// Builds the approval card. Its subject holds the tier and every card's
/// key, since the phone question shows the subject and no preview. Its
/// full text holds the folder's whole path and `run.md` whole.
fn build_approval_card(checked: &CheckedRun) -> Value {
    let count = match checked.keys.len() {
        1 => "1 card".to_owned(),
        count => format!("{count} cards"),
    };
    let preview_rows = build_preview_rows(&checked.card_lines);
    // The run's number names the request, so the card has no `where` row.
    json!({
        "tool": "Hub",
        "action": "start auto run",
        "target": checked.number.to_string(),
        "subject": format!("{}, {count}: {}", checked.tier, checked.keys.join(", ")),
        "preview": {"text": preview_rows.join("\n")},
        "full": format!(
            "run.md in {}\n{}",
            checked.folder.path().display(),
            checked.run_md
        ),
        "risk": "normal",
        "phone": "ask",
    })
}

/// Returns one row for each card, cut to `CARD_WIDTH`. When the cards need
/// more than `PREVIEW_ROWS`, the last row counts the cards left out, so no
/// card is hidden without a mark.
fn build_preview_rows(card_lines: &[String]) -> Vec<String> {
    let mut rows: Vec<String> = card_lines
        .iter()
        .map(|line| cut_to_card_width(line))
        .collect();
    if rows.len() > PREVIEW_ROWS {
        let left_out = rows.len() - (PREVIEW_ROWS - 1);
        rows.truncate(PREVIEW_ROWS - 1);
        rows.push(format!("({left_out} more cards; v shows all)"));
    }
    rows
}

/// Returns `line` when it fits a row, else its start with `CUT_MARK` at the
/// end, so a cut row says that it was cut.
fn cut_to_card_width(line: &str) -> String {
    if line.chars().count() <= CARD_WIDTH {
        return line.to_owned();
    }
    let kept: String = line.chars().take(CARD_WIDTH - CUT_MARK.len()).collect();
    format!("{kept}{CUT_MARK}")
}
