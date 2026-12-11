//! A message queued behind a running turn is sent when that turn ends, even when its chat
//! is no longer on show: another chat tab, or another profile, is.
use super::background::{parked, pump, said, two_profiles};
use super::*;

/// Starts alpha's chat, leaves its turn waiting on an approval, queues `after` behind it and
/// answers the approval, so the turn ends just after the caller moves away.
fn queue_behind_a_turn(app: &mut App) {
    app.config.agent.default_profile = Some("alpha".into());
    app.sync_agent_profile();
    app.send_acp_prompt("ask");
    pump(app, |a| !a.agent.acp.pending.is_empty());
    app.send_acp_prompt("after");
    let queued = app
        .agent
        .acp
        .queue
        .iter()
        .map(|(text, _)| text)
        .collect::<Vec<_>>();
    assert_eq!(queued, ["after"], "a message sent while busy waits");
    let id = app.agent.acp.pending[0].request_id;
    app.answer_active_acp_permission(id, "allow");
}

#[test]
fn a_queued_message_goes_when_its_parked_chat_tab_finishes_the_turn() {
    let (_scratch, mut app) = two_profiles();
    queue_behind_a_turn(&mut app);
    let first = app.agent.acp.connection_id;
    app.start_new_acp_session();
    pump(&mut app, |a| {
        a.agent.connections.parked_chats.values().any(|chat| {
            chat.connection_id == first
                && chat.phase == AcpPhase::Idle
                && said(&chat.entries, "alpha says after")
        })
    });
}

#[test]
fn a_queued_message_goes_when_its_background_profile_finishes_the_turn() {
    let (_scratch, mut app) = two_profiles();
    queue_behind_a_turn(&mut app);
    app.select_agent_profile("beta".into());
    pump(&mut app, |a| {
        let alpha = parked(a, "alpha");
        alpha.phase == AcpPhase::Idle && said(&alpha.entries, "alpha says after")
    });
    assert!(!said(&app.agent.acp.entries, "alpha"));
}
