//! Values the `mod tests` blocks in `src/` share. Tests in `tests/`
//! cannot see this file and keep their own copy in `tests/common`.

use jiff::SignedDuration;

use crate::external::cards::{CardKey, Stage};
use crate::external::git::Unsaved;
use crate::external::herdr::{Agent, AgentKind, AgentStatus};
use crate::messages::outbox::MessageCounts;
use crate::sessions::lifecycle::{CardFacts, ReportFacts, SessionFacts};
use crate::shared::parked_records::ParkedRecord;

/// One unfocused OpenCode agent in workspace `w1`, with pane
/// `w1:<name>`, tab `w1:t-<name>`, state change 1, no session ID, no
/// mark, no folders, no machine and no `go_to` token.
pub(crate) fn make_agent(name: &str, status: AgentStatus) -> Agent {
    Agent {
        name: name.to_owned(),
        status,
        kind: AgentKind::OpenCode,
        session_id: None,
        pane_id: format!("w1:{name}"),
        tab_id: format!("w1:t-{name}"),
        workspace_id: "w1".to_owned(),
        focused: false,
        marked: false,
        marked_on_idle_or_done: false,
        state_seq: 1,
        folders: Vec::new(),
        machine: None,
        go_to: None,
    }
}

/// One finished worker, the state table's base row, which parks. It is
/// an idle OpenCode agent with session `ses_worker`, its card needing
/// the user's review with no open question, its report read an hour
/// ago, nothing waiting, its worktree clean, no approval and no open
/// wait.
pub(crate) fn make_facts(name: &str) -> SessionFacts {
    SessionFacts {
        name: name.to_owned(),
        agent: Some(Agent {
            session_id: Some("ses_worker".to_owned()),
            ..make_agent(name, AgentStatus::Idle)
        }),
        parked: None,
        card: Some(CardFacts {
            key: CardKey::find_in_name(name).unwrap_or_else(|| "DEMO-KB-007".parse().unwrap()),
            stage: Stage::InReview,
            has_open_question: false,
            newer_session_live: false,
            from_report: false,
        }),
        card_unknown: false,
        reports: ReportFacts {
            unread: false,
            ever_reported: true,
            replied_since_report: false,
            newest_has_review: false,
        },
        messages: MessageCounts::default(),
        unsaved: Unsaved::Clean,
        approval_pending: false,
        request_needs_newer_hub: false,
        filed_request_recently: false,
        wait_open: false,
        handed_off: false,
        in_desk: false,
        finished_ago: Some(SignedDuration::from_hours(1)),
        context_tokens: None,
    }
}

/// A parked record for NAME's OpenCode session `ses_<NAME>` on card
/// `DEMO-KB-007`, parked at `2026-11-10T22:41:00Z`.
pub(crate) fn make_parked_record(name: &str) -> ParkedRecord {
    ParkedRecord {
        name: name.to_owned(),
        session_id: format!("ses_{name}"),
        card: "DEMO-KB-007".parse().unwrap(),
        workspace_label: "DEMO-KB-007 impl".to_owned(),
        parked_at: "2026-11-10T22:41:00Z".parse().unwrap(),
    }
}
