use super::{AcpPhase, tool};
use egui::{Color32, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
use tiny_core::agent::acp::ToolUpdate;

#[test]
fn tool_receipts_open_independently_in_compact_and_wide_chats() {
    let card = ToolUpdate {
        metadata: Default::default(),
        id: "synthetic".into(),
        title: "Activate skill · workspace/qa".into(),
        outcome: tiny_core::agent::event::Outcome::Ok(String::new()),
        locations: vec![],
        has_diff: false,
        request: Some("id  workspace/qa".into()),
        output: Some("path  skills/qa/SKILL.md".into()),
    };
    for width in [280.0, 720.0] {
        let ctx = tiny_ui::typeface::test_context();
        ctx.global_style_mut(|s| s.animation_time = 0.0);
        let frame = |card: &ToolUpdate, events: Vec<Event>| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 600.0))),
                events,
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| {
                let scroll = ui.make_persistent_id("chat");
                tool::show(
                    ui,
                    card,
                    (AcpPhase::Idle, false),
                    scroll,
                    (Color32::WHITE, Color32::GRAY, Color32::GREEN),
                    &mut None,
                );
            });
            assert!(output.shapes.iter().all(|s| {
                !matches!(&s.shape, egui::Shape::Rect(rect)
                    if rect.rect.width() > width * 0.85 && rect.stroke.width > 0.0)
            }));
            let labels = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => {
                        Some((t.galley.job.text.clone(), t.visual_bounding_rect().center()))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            output.drop_without_applying_deltas();
            labels
        };
        let _ = frame(&card, vec![]);
        for (label, expected) in [
            ("Request", card.request.as_deref().unwrap()),
            ("Output", card.output.as_deref().unwrap()),
        ] {
            frame(&card, vec![]);
            let key = format!("acp-{}:synthetic", label.to_lowercase());
            let pos = crate::shell::smoke::button_rect(&ctx, &key)
                .unwrap()
                .center();
            for event in [
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ] {
                frame(&card, vec![event]);
            }
            assert!(
                frame(&card, vec![])
                    .iter()
                    .any(|(line, _)| line == expected)
            );
        }
        let denied = ToolUpdate {
            outcome: tiny_core::agent::event::Outcome::Error(
                "The user denied this tool call".to_owned(),
            ),
            output: None,
            ..card.clone()
        };
        let rows = frame(&denied, vec![]);
        assert!(rows.iter().any(|(text, _)| text == "Denied"));
        assert!(!rows.iter().any(|(text, _)| text.ends_with("Output")));
    }
}
