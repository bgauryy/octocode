use super::*;
use crate::shell::smoke::button_rect;

#[test]
fn chat_accessibility_keeps_a_name_while_typing() {
    for text in ["", "A draft"] {
        let ctx = tiny_ui::typeface::test_context();
        ctx.enable_accesskit();
        let id = egui::Id::NULL.with("draft");
        let mut draft = text.to_owned();
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            draft_input(ui, &mut draft, id, false, id);
        });
        frame.textures_delta.clear();
        let tree = frame.platform_output.accesskit_update.unwrap();
        let (_, input) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == egui::Role::MultilineTextInput)
            .unwrap();
        assert_eq!(input.label(), Some("Message the agent"));
    }
}

#[test]
fn send_stays_put_in_every_phase_and_stop_sits_beside_it_while_a_turn_runs() {
    let home = super::super::tests::tmp_dir();
    let root = super::super::tests::tmp_dir();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let ctx = tiny_ui::typeface::test_context();
    let rect = |app: &mut App, phase, label| {
        app.agent.acp.phase = phase;
        app.agent.acp.draft = "next step".into();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.draw_acp_composer(ui, egui::Id::NULL.with("test-chat"));
        });
        output.drop_without_applying_deltas();
        button_rect(&ctx, label).expect("action")
    };
    let send = rect(&mut app, AcpPhase::Idle, "Send");
    for phase in [
        AcpPhase::Busy,
        AcpPhase::Cancelling,
        AcpPhase::Compacting,
        AcpPhase::Starting,
    ] {
        assert_eq!(rect(&mut app, phase, "Send"), send, "{phase:?}");
    }
    let stop = rect(&mut app, AcpPhase::Busy, "Stop");
    assert_eq!(rect(&mut app, AcpPhase::Cancelling, "Stop"), stop);
    assert!(stop.right() <= send.left());
}

#[test]
fn a_message_sent_while_busy_or_compacting_waits_and_shows_its_row() {
    let home = super::super::tests::tmp_dir();
    let root = super::super::tests::tmp_dir();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    app.agent.acp.session_id = Some("s1".into());
    for phase in [AcpPhase::Busy, AcpPhase::Compacting] {
        app.agent.acp.phase = phase;
        app.send_acp_prompt("after this");
    }
    let queue = &app.agent.acp.queue;
    assert_eq!(
        queue.iter().collect::<Vec<_>>(),
        ["after this", "after this"]
    );
    let ctx = tiny_ui::typeface::test_context();
    let output = ctx.run_ui(egui::RawInput::default(), |ui| {
        app.draw_acp_composer(ui, egui::Id::NULL.with("test-chat"));
    });
    output.drop_without_applying_deltas();
    for name in ["Edit queued 1", "Send queued 1 now", "Remove queued 1"] {
        assert!(button_rect(&ctx, name).is_some(), "{name}");
    }
    app.apply_queue_action(0, queue_rows::QueueAction::Edit(1));
    assert_eq!(app.agent.acp.draft, "after this");
    assert_eq!(app.agent.acp.queue.len(), 1);
}

#[test]
fn draft_grows_with_wrapped_lines_without_moving_actions_on_the_first_letter() {
    let ctx = tiny_ui::typeface::test_context();
    let key = egui::Id::NULL.with("wrap-draft");
    let render = |text: &str| {
        let mut draft = text.to_owned();
        let mut next = 0.0;
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(230.0, 180.0));
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ui| {
                let before = height(ui, !draft.is_empty(), key);
                ui.set_max_height(before);
                draft_input(ui, &mut draft, key.with("input"), false, key);
                next = height(ui, !draft.is_empty(), key);
            },
        );
        output.drop_without_applying_deltas();
        next
    };
    let single = render("");
    assert!((render("a") - single).abs() < f32::EPSILON);
    let wrapped = render(&"workspace ".repeat(8));
    let many = render(&"workspace ".repeat(128));
    assert!(single < wrapped && wrapped <= many);
    assert!((render(&"workspace ".repeat(256)) - many).abs() < f32::EPSILON);
    assert!((render("") - single).abs() < f32::EPSILON);
}
