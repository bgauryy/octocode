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
        queue.iter().map(|(t, _)| t).collect::<Vec<_>>(),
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

#[test]
fn a_fresh_catalog_chat_paints_the_meter_before_the_first_request() {
    let home = super::super::tests::tmp_dir();
    let root = super::super::tests::tmp_dir();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let profile = tiny_core::config::AgentProfile {
        kind: AgentKind::Api,
        models: vec!["chat".into()],
        model_windows: [("chat".into(), 200_000)].into(),
        ..Default::default()
    };
    app.config.agent.profiles.insert("gateway".into(), profile);
    app.config.agent.default_profile = Some("gateway".into());
    let ctx = tiny_ui::typeface::test_context();
    ctx.run_ui(egui::RawInput::default(), |ui| {
        app.draw_acp_composer(ui, egui::Id::NULL.with("empty-chat"));
    })
    .drop_without_applying_deltas();
    assert!(button_rect(&ctx, "Context meter").is_some());
}

#[test]
fn the_context_meter_sits_left_of_send_and_a_click_offers_compact() {
    let home = super::super::tests::tmp_dir();
    let root = super::super::tests::tmp_dir();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let mut usage = tiny_core::agent::usage::TurnUsage::default();
    usage.context = Some(tiny_core::agent::usage::ContextWindow {
        used: 150_000,
        size: 200_000,
    });
    app.agent.acp.turn.report(&usage);
    let ctx = tiny_ui::typeface::test_context();
    let frame = |app: &mut App, events: Vec<egui::Event>| {
        let raw = egui::RawInput {
            events,
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| {
            app.draw_acp_composer(ui, egui::Id::NULL.with("test-chat"));
        })
        .drop_without_applying_deltas();
    };
    frame(&mut app, vec![]);
    let meter = button_rect(&ctx, "Context meter").expect("meter");
    let send = button_rect(&ctx, "Send").expect("send");
    assert!(meter.right() <= send.left());
    let pos = meter.center();
    for pressed in [true, false] {
        frame(
            &mut app,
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
    assert_eq!(app.agent.acp.draft, "/compact ");
}

#[test]
fn add_context_starts_an_at_word_and_an_empty_send_still_reads() {
    let home = super::super::tests::tmp_dir();
    let root = super::super::tests::tmp_dir();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let ctx = tiny_ui::typeface::test_context();
    let output = ctx.run_ui(egui::RawInput::default(), |ui| {
        app.draw_acp_composer(ui, egui::Id::NULL.with("test-chat"));
    });
    output.drop_without_applying_deltas();
    assert!(button_rect(&ctx, "Add context (@)").is_some());
    app.agent.acp.draft = "look at".into();
    app.start_reference(egui::Id::NULL.with("draft"));
    assert_eq!(app.agent.acp.draft, "look at @");
    let colors = &app.theme;
    let fill = theme::mix(colors.panel, colors.text, 0.10);
    let ink = theme::ink_on(colors.weak_text, colors.text, fill);
    assert!(theme::contrast(ink, fill) >= theme::TEXT_CONTRAST);
}

/// The strokes of the rectangles a frame painted.
fn strokes(shapes: &[egui::epaint::ClippedShape]) -> Vec<egui::Color32> {
    shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Rect(rect) if rect.stroke.width > 0.0 => Some(rect.stroke.color),
            _ => None,
        })
        .collect()
}

#[test]
fn the_field_rings_with_the_accent_only_while_it_has_the_focus() {
    let home = super::super::tests::tmp_dir();
    let root = super::super::tests::tmp_dir();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let ctx = tiny_ui::typeface::test_context();
    let draw = |app: &mut App| {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.draw_acp_composer(ui, egui::Id::NULL.with("test-chat"));
        });
        output.textures_delta.clear();
        output.shapes
    };
    let accent = app.theme.accent;
    let at_rest = strokes(&draw(&mut app));
    assert!(!at_rest.is_empty());
    assert!(
        !at_rest.contains(&accent),
        "an unfocused field draws the neutral hairline"
    );
    app.agent.acp.focus_input = true;
    draw(&mut app);
    let focused = strokes(&draw(&mut app));
    assert!(
        focused.contains(&accent),
        "the focused field draws the accent ring"
    );
}

#[test]
fn queue_rows_above_do_not_change_the_fields_padding_or_height() {
    use crate::agent::acp::queue::Queued;
    let home = super::super::tests::tmp_dir();
    let root = super::super::tests::tmp_dir();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let ctx = tiny_ui::typeface::test_context();
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 600.0));
    let measure = |app: &mut App| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ui| app.agent_chat_body(ui),
        )
        .textures_delta
        .clear();
        let input = button_rect(&ctx, "acp-input").expect("draft");
        let send = button_rect(&ctx, "Send").expect("send");
        (
            input.height(),
            send.top() - input.bottom(),
            bounds.bottom() - send.bottom(),
        )
    };
    let alone = measure(&mut app);
    app.agent.acp.session_id = Some("s1".into());
    app.agent.acp.phase = AcpPhase::Busy;
    for text in ["first", "second"] {
        assert!(app.agent.acp.queue.push(Queued::text(text)).is_ok());
    }
    let queued = measure(&mut app);
    for (a, b) in [
        (alone.0, queued.0),
        (alone.1, queued.1),
        (alone.2, queued.2),
    ] {
        assert!((a - b).abs() < 0.5, "{alone:?} vs {queued:?}");
    }
}

#[test]
fn busy_draft_names_its_queue_action_and_keeps_stop_independent() {
    let ctx = tiny_ui::typeface::test_context();
    let colors = theme::Theme::base(false).legible();
    for phase in [AcpPhase::Busy, AcpPhase::Compacting, AcpPhase::LoadingSaved] {
        let mut labels = Vec::new();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            actions::row(
                ui,
                &colors,
                None,
                &actions::Row {
                    phase,
                    draft: actions::Draft::Sendable,
                    allow_file: true,
                    compact_context: None,
                    starters: false,
                    meter: None,
                },
            );
        });
        for shape in &output.shapes {
            if let egui::Shape::Text(text) = &shape.shape {
                labels.push(text.galley.text().to_owned());
            }
        }
        output.drop_without_applying_deltas();
        assert!(
            labels.iter().any(|text| text == "Queue"),
            "{phase:?}: {labels:?}"
        );
    }
}
