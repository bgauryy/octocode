use super::{AcpPhase, tool};
use egui::{Color32, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
use tiny_core::agent::acp::ToolUpdate;

fn receipt_frame(
    ctx: &egui::Context,
    width: f32,
    card: &ToolUpdate,
    grouped: bool,
    events: Vec<Event>,
) -> Vec<String> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 600.0))),
        events,
        ..Default::default()
    };
    let output = ctx.run_ui(input, |ui| {
        let scroll = ui.make_persistent_id("chat");
        let colors = (Color32::WHITE, Color32::GRAY, Color32::GREEN, Color32::BLUE);
        if grouped {
            let second = ToolUpdate {
                id: "next".into(),
                output: None,
                ..card.clone()
            };
            tool::run::show(
                ui,
                &[
                    crate::agent::acp::ChatEntry::Tool(card.clone()),
                    crate::agent::acp::ChatEntry::Tool(second),
                ],
                scroll,
                colors,
                &mut None,
            );
        } else {
            tool::show(ui, card, (AcpPhase::Idle, false), scroll, colors, &mut None);
        }
    });
    assert!(output.shapes.iter().all(|s| {
        !matches!(&s.shape, egui::Shape::Rect(rect)
            if rect.rect.right() > width + 1.0)
    }));
    let labels = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
            _ => None,
        })
        .collect();
    output.drop_without_applying_deltas();
    labels
}

#[test]
fn tool_receipts_open_independently_in_compact_and_wide_chats() {
    let card = ToolUpdate {
        metadata: tiny_core::agent::acp::ToolMetadata {
            name: Some("activate_skill".into()),
            kind: Some("execute".into()),
            ..tiny_core::agent::acp::ToolMetadata::default()
        },
        id: "synthetic".into(),
        title: "Activate skill · workspace/qa".into(),
        outcome: tiny_core::agent::event::Outcome::Ok(String::new()),
        locations: vec![],
        has_diff: false,
        request: Some("id  workspace/qa".into()),
        output: Some("path  skills/qa/SKILL.md".into()),
        diffs: Vec::new(),
        workers: None,
    };
    for width in [280.0, 720.0] {
        let ctx = tiny_ui::typeface::test_context();
        ctx.global_style_mut(|s| s.animation_time = 0.0);
        let frame =
            |card: &ToolUpdate, grouped, events| receipt_frame(&ctx, width, card, grouped, events);
        let raw_output = card.output.as_deref().unwrap();
        assert!(
            !frame(&card, false, vec![])
                .iter()
                .any(|text| text == raw_output)
        );
        for (label, expected) in [
            ("Call", ""),
            ("Request", card.request.as_deref().unwrap()),
            ("Output", card.output.as_deref().unwrap()),
        ] {
            let rows = frame(&card, false, vec![]);
            assert!(!rows.iter().any(|text| text == raw_output));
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
                frame(&card, false, vec![event]);
            }
            assert!(
                expected.is_empty()
                    || frame(&card, false, vec![])
                        .iter()
                        .any(|line| line == expected)
            );
        }
        let rows = frame(&card, true, vec![]);
        assert!(
            rows.iter().any(|text| text == raw_output),
            "an open receipt stays open when its call joins a batch"
        );
        let denied = ToolUpdate {
            outcome: tiny_core::agent::event::Outcome::Error(
                "The user denied this tool call".to_owned(),
            ),
            output: None,
            ..card.clone()
        };
        let rows = frame(&denied, false, vec![]);
        assert!(rows.iter().any(|text| text == "Denied"));
        assert!(!rows.iter().any(|text| text.ends_with("Output")));
    }
}

#[test]
fn tool_card_animates_both_directions_and_snaps_when_motion_is_disabled() {
    for animation_time in [0.0, 0.3] {
        let ctx = tiny_ui::typeface::test_context();
        ctx.global_style_mut(|style| style.animation_time = animation_time);
        let card = ToolUpdate {
            id: "motion".into(),
            title: "Inspect workspace".into(),
            metadata: tiny_core::agent::acp::ToolMetadata::default(),
            outcome: tiny_core::agent::event::Outcome::Ok(String::new()),
            locations: vec![],
            has_diff: false,
            request: Some("workspace root".into()),
            output: Some("inspection complete".into()),
            diffs: Vec::new(),
            workers: None,
        };
        let frame = |time: f64, events: Vec<Event>| {
            let mut height = 0.0;
            ctx.run_ui(
                RawInput {
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(720.0, 600.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    tool::show(
                        ui,
                        &card,
                        (AcpPhase::Idle, false),
                        egui::Id::unique("chat"),
                        (Color32::WHITE, Color32::GRAY, Color32::GREEN, Color32::BLUE),
                        &mut None,
                    );
                    height = ui.min_rect().height();
                },
            )
            .drop_without_applying_deltas();
            height
        };
        let closed = frame(0.0, vec![]);
        let click = |time: f64| {
            let pos = crate::shell::smoke::button_rect(&ctx, "acp-call:motion")
                .unwrap()
                .center();
            frame(
                time,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
            frame(
                time + 0.01,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                }],
            );
        };
        click(0.1);
        let opening = frame(0.2, vec![]);
        let opened = frame(0.6, vec![]);
        assert!(opened > closed, "opening must reveal the controls");
        click(0.7);
        let closing = frame(0.8, vec![]);
        let settled = frame(1.2, vec![]);
        assert!((settled - closed).abs() < 1.0);
        if animation_time > 0.0 {
            assert!(
                opening > closed && opening < opened,
                "opening must have an intermediate height"
            );
            assert!(
                closing > closed && closing < opened,
                "closing must have an intermediate height"
            );
        } else {
            assert!((opening - opened).abs() < f32::EPSILON);
            assert!((closing - closed).abs() < f32::EPSILON);
        }
    }
}

#[test]
fn tool_disclosure_exposes_outcome_and_expansion_to_assistive_technology() {
    let card = ToolUpdate {
        metadata: tiny_core::agent::acp::ToolMetadata::default(),
        id: "accessible-read".into(),
        title: "Read file".into(),
        outcome: tiny_core::agent::event::Outcome::Running,
        locations: vec![],
        has_diff: false,
        request: Some("src/main.rs".into()),
        output: None,
        diffs: vec![],
        workers: None,
    };
    let ctx = tiny_ui::typeface::test_context();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    let frame = |events| {
        let mut output = ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                let scroll = ui.make_persistent_id("accessible-chat");
                tool::show(
                    ui,
                    &card,
                    (AcpPhase::Busy, true),
                    scroll,
                    (Color32::WHITE, Color32::GRAY, Color32::GREEN, Color32::BLUE),
                    &mut None,
                );
            },
        );
        output.textures_delta.clear();
        let tree = output.platform_output.accesskit_update.as_ref().unwrap();
        let button = tree
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == egui::Role::Button && node.label() == Some("Read file · In progress")
            })
            .expect("named tool and actual state");
        assert_eq!(button.1.toggled(), None);
        assert_eq!(button.1.is_selected(), None);
        let expanded = button.1.is_expanded();
        output.drop_without_applying_deltas();
        expanded
    };
    assert_eq!(frame(vec![]), Some(false));
    let pos = crate::shell::smoke::button_rect(&ctx, "acp-call:accessible-read")
        .unwrap()
        .center();
    for pressed in [true, false] {
        frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    assert_eq!(frame(vec![]), Some(true));
}
