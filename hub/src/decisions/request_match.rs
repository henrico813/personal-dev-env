//! Tells whether an approval request came from a session. It
//! matches by the session's Herdr pane or its session ID.

use crate::external::herdr::Agent;
use crate::external::requests::RequestSource;

/// Tells whether one of the requests came from the agent's pane or
/// session.
pub(crate) fn match_open_request(agent: &Agent, requests: &[RequestSource]) -> bool {
    requests
        .iter()
        .any(|request| is_request_from(agent, request))
}

/// Tells whether the request came from the agent's pane or session.
pub(crate) fn is_request_from(agent: &Agent, request: &RequestSource) -> bool {
    request.pane_id.as_deref() == Some(agent.pane_id.as_str())
        || (request.session_id.is_some() && request.session_id == agent.session_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::external::herdr::AgentStatus;
    use crate::sessions::test_values::make_agent;

    /// An open request keeps its session open, so the agent can read
    /// the result after the user approves. Matching the wrong session
    /// lets the tidy pass close the one that waits. A request and an
    /// agent that both lack a session ID must not match.
    #[test]
    fn match_open_request_needs_pane_or_session() {
        struct Case {
            name: &'static str,
            request: RequestSource,
            agent_session: Option<&'static str>,
            matched: bool,
        }
        let make_request = |pane_id: Option<&str>, session_id: Option<&str>| RequestSource {
            pane_id: pane_id.map(str::to_owned),
            session_id: session_id.map(str::to_owned),
        };
        let cases = [
            Case {
                name: "same-pane",
                request: make_request(Some("w1:demo-kb-007-impl"), None),
                agent_session: None,
                matched: true,
            },
            Case {
                name: "same-session",
                request: make_request(Some("w1:p9"), Some("ses_007")),
                agent_session: Some("ses_007"),
                matched: true,
            },
            Case {
                name: "other-session",
                request: make_request(None, Some("ses_009")),
                agent_session: Some("ses_007"),
                matched: false,
            },
            Case {
                name: "neither-has-session",
                request: make_request(Some("w1:p9"), None),
                agent_session: None,
                matched: false,
            },
        ];

        for case in cases {
            let agent = Agent {
                session_id: case.agent_session.map(str::to_owned),
                ..make_agent("demo-kb-007-impl", AgentStatus::Idle)
            };

            let matched = match_open_request(&agent, &[case.request]);

            assert_eq!(matched, case.matched, "{}", case.name);
        }
    }
}
