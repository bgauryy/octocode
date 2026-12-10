use super::*;

#[test]
fn acp_chunks_coalesce_and_tool_calls_feed_both_chat_and_activity_panel() {
    let (home, ws) = (tmp_dir(), tmp_dir());
    let mut app = App::for_test(home.path().into(), ws.path().into(), true);
    write(ws.path().join("src_a.rs"), "fn main() {}\n").unwrap();
    app.config.agent.mcp = false;
    app.config.agent.protocol = tiny_core::config::AgentProtocol::Acp;
    let ev = AgentEvent::now("mcp.1", "claude-code", "edit", Outcome::Ok(String::new()))
        .with_target("src_a.rs", Some(1), true);
    crate::agent::handle(&mut app, req(Call::Record(ev)));
    for e in sample_acp_events() {
        app.on_acp_event(e);
    }
    let ent = &app.agent.acp.entries;
    assert_eq!(app.agent.acp.session_id.as_deref(), Some("sess-42"));
    assert_eq!((ent.len(), app.agent.activity.len()), (4, 2));
    assert!(matches!(&ent[0], ChatEntry::Thought { text, .. } if text == "Checking file."));
    assert!(matches!(&ent[1], ChatEntry::Agent { text, .. } if text == "Updated `src_a.rs`."));
    assert!(matches!(
        &ent[2],
        ChatEntry::Tool(t) if t.title == "Edit file" && t.locations.len() == 1 && t.has_diff && matches!(t.outcome, Outcome::Ok(_))
    ));

    let activity = app.agent.activity.iter().next().unwrap();
    assert_eq!(
        (activity.tool.as_str(), activity.path.as_deref()),
        ("Edit file", Some("src_a.rs"))
    );
    app.show_agent_panel = true;
    let ctx = tiny_ui::typeface::test_context();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
    let mut run = |tab, events| {
        app.agent.tab = tab;
        let inp = egui::RawInput {
            screen_rect: Some(rect),
            events,
            ..Default::default()
        };
        ctx.run_ui(inp, |ui| app.right_panel(ui))
            .textures_delta
            .clear();
    };
    run(crate::agent::AgentTab::Chat, vec![]);
    assert!(crate::shell::smoke::button_rect(&ctx, "acp-perm:Allow once").is_none());
    let pos = crate::shell::smoke::button_rect(&ctx, "acp-call:tc-1")
        .unwrap()
        .center();
    for pressed in [true, false] {
        run(
            crate::agent::AgentTab::Chat,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    run(crate::agent::AgentTab::Chat, vec![]);
    assert!(crate::shell::smoke::button_rect(&ctx, "acp-tool:tc-1").is_some());
    run(crate::agent::AgentTab::Activity, vec![]);
    assert!(crate::shell::smoke::button_rect(&ctx, "activity:0").is_some());
}
