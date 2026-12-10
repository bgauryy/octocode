//! A fixed specimen of expanded thinking, public tool purposes and stable history rows.
use super::{AcpEvent, AcpPhase, App, Outcome, events, session};

pub(super) fn show(app: &mut App) {
    use tiny_core::agent::acp::SessionSummary;
    app.agent.acp.browser.open = Some(true);
    app.agent.acp.capabilities.can_list_sessions = true;
    app.agent.acp.capabilities.can_load_session = true;
    app.agent.acp.sessions = [
        (session(), "Improve chat experience"),
        ("earlier".into(), "Review session switching"),
    ]
    .into_iter()
    .map(|(id, title)| SessionSummary {
        plan_progress: None,
        id,
        title: title.into(),
        updated_at: None,
        updated_at_unix: None,
    })
    .collect();
    for event in [
        events::user("Make chat activity easier to follow."),
        events::thought("I will check the chat layout and session navigation."),
        events::tool(
            "inspect",
            "Inspect chat layout",
            Outcome::Ok(String::new()),
            (
                Some(
                    "goal  Keep session navigation stable\nreason  Status changes must not move click targets",
                ),
                None,
            ),
            None,
        ),
        events::tool(
            "verify",
            "Verify navigation",
            Outcome::Ok(String::new()),
            (Some("goal  Preserve drafts when switching chats"), None),
            None,
        ),
        AcpEvent::TurnFinished {
            session_id: session(),
            stop_reason: "end_turn".into(),
            usage: None,
        },
    ] {
        app.on_acp_event(event);
    }
    app.agent.acp.phase = AcpPhase::Idle;
}
