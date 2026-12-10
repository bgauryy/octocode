//! Docked chats off show, a chat started with no profile, and the history rows that lead
//! back to another profile's live chats.
use super::background::{PEER, noticed, pump, said, two_profiles};
use super::*;

#[test]
fn a_docked_chat_that_is_not_on_show_keeps_working() {
    let (_scratch, mut app) = two_profiles();
    app.config.agent.default_profile = Some("alpha".into());
    app.sync_agent_profile();
    app.place_chat_in_editor();
    app.split_chat("beta");
    app.with_dock_chat(|app| app.send_acp_prompt("ask"));
    app.clear_dock_profile();
    let key = profile_key(&app.config, Some("beta")).expect("configured profile");
    pump(&mut app, |a| {
        !a.agent.connections.docked[&key].pending.is_empty()
    });
    assert!(
        noticed(&app, "beta · "),
        "the notice names the docked profile"
    );

    app.split_chat("beta");
    app.with_dock_chat(|app| {
        let id = app.agent.acp.pending[0].request_id;
        app.answer_active_acp_permission(id, "allow");
    });
    pump(&mut app, |a| {
        said(&a.agent.connections.docked[&key].entries, "beta approved")
    });
    assert!(!said(&app.agent.acp.entries, "beta"));
}

#[test]
fn a_chat_started_without_a_profile_keeps_working_after_a_default_is_set() {
    let (scratch, mut app) = two_profiles();
    let peer = scratch.path().join("peer.py");
    assert!(std::fs::read_to_string(&peer).is_ok_and(|text| text == PEER));
    app.config.agent.protocol = AgentProtocol::Acp;
    app.config.agent.command = Some(format!("python3 {} plain", peer.display()));
    app.sync_agent_profile();
    assert_eq!(app.current_profile_name(), None);
    app.send_acp_prompt("ask");
    app.config.agent.default_profile = Some("alpha".into());
    app.sync_agent_profile();
    assert_eq!(app.current_profile_name(), Some("alpha"));
    let key = profile_key(&app.config, None).expect("configured agent");
    pump(&mut app, |a| {
        !a.agent.connections.inactive[&key].0.pending.is_empty()
    });
    assert!(noticed(&app, "Default agent · "));
    assert!(app.agent.acp.entries.is_empty());
}

fn draw(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) {
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(850.0, 500.0));
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(bounds),
            events,
            ..Default::default()
        },
        |ui| app.agent_chat_body(ui),
    )
    .textures_delta
    .clear();
}

#[test]
fn chat_history_lists_other_profiles_and_a_click_returns_to_the_live_chat() {
    let (_scratch, mut app) = two_profiles();
    app.config.agent.default_profile = Some("alpha".into());
    app.sync_agent_profile();
    app.send_acp_prompt("hello");
    pump(&mut app, |a| {
        a.agent.acp.phase == AcpPhase::Idle && said(&a.agent.acp.entries, "alpha says hello")
    });
    let alpha = app.agent.acp.connection_id;
    app.select_agent_profile("beta".into());
    app.agent.acp.browser.open = Some(true);
    let ctx = tiny_ui::typeface::test_context();
    draw(&ctx, &mut app, Vec::new());
    let generation = app.agent.connections.generation;
    let pos = crate::shell::smoke::button_rect(&ctx, "profile-chat:alpha")
        .expect("alpha's live chat is listed")
        .center();
    for pressed in [true, false] {
        let click = egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(&ctx, &mut app, vec![egui::Event::PointerMoved(pos), click]);
    }
    assert_eq!(app.current_profile_name(), Some("alpha"));
    assert_eq!(app.agent.acp.connection_id, alpha);
    assert_eq!(
        app.agent.connections.generation, generation,
        "no new connection"
    );
    assert!(said(&app.agent.acp.entries, "alpha says hello"));
}
