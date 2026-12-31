//! Builds the start of an Antigravity (`agy`) worker. The hub reads no
//! Antigravity sessions, since Herdr reports no session ID for one, so
//! this module has no `PROGRAM` and no entry in `ProgramName::ALL`.

use serde_json::json;

use super::ProgramStart;

/// Herdr's `--kind` for Antigravity panes.
const HERDR_KIND: &str = "agy";

/// Returns the start of an Antigravity worker that stops at no prompt.
/// `--dangerously-skip-permissions` skips tool approval prompts, and
/// `--settings` trusts `trusted_folder` for this session only, so the
/// worker never asks whether to trust a new folder. A `None` model
/// keeps Antigravity's default.
///
/// For `/w/demo` with no model, the arguments are
/// `--dangerously-skip-permissions --settings {"trustedWorkspaces":["/w/demo"]}`.
pub fn build_start(model: Option<&str>, trusted_folder: &str) -> ProgramStart {
    let settings = json!({ "trustedWorkspaces": [trusted_folder] }).to_string();
    let mut args = Vec::new();
    if let Some(model) = model {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    args.extend([
        "--dangerously-skip-permissions".to_owned(),
        "--settings".to_owned(),
        settings,
    ]);
    ProgramStart {
        kind: HERDR_KIND,
        args,
    }
}
