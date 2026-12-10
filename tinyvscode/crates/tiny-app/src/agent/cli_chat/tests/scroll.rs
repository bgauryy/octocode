use super::*;
use egui::{Event as InputEvent, Modifiers, Pos2, RawInput, Rect, Shape, vec2};
use std::fmt::Write as _;

fn render(
    ctx: &egui::Context,
    app: &mut App,
    step: u32,
    events: Vec<InputEvent>,
) -> Vec<(String, Pos2)> {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420.0, 600.0))),
            time: Some(f64::from(step) / 10.0),
            events,
            ..Default::default()
        },
        |ui| app.cli_chat_panel(ui),
    );
    output.textures_delta.clear();
    output
        .shapes
        .iter()
        .filter_map(|shape| {
            let Shape::Text(text) = &shape.shape else {
                return None;
            };
            let center = text.visual_bounding_rect().center();
            shape
                .clip_rect
                .contains(center)
                .then(|| (text.galley.text().to_owned(), center))
        })
        .collect()
}

#[test]
fn reading_cli_output_preserves_position_and_offers_a_return_to_latest() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/ux-components/tests");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let mut app = App::for_test(dir.path().join("home"), dir.path().into(), true);
    let text = |count| {
        (0..count).fold(String::new(), |mut text, n| {
            write!(text, "Paragraph {n}\n\n").unwrap();
            text
        })
    };
    app.agent.cli_chat.active_mut().turns.push(Turn {
        reply: text(70),
        outcome: Outcome::Done,
        ..Default::default()
    });
    let ctx = tiny_ui::typeface::test_context();
    ctx.global_style_mut(|s| s.animation_time = 0.0);
    for step in 0..4 {
        render(&ctx, &mut app, step, vec![]);
    }
    render(
        &ctx,
        &mut app,
        4,
        vec![
            InputEvent::PointerMoved(egui::pos2(200.0, 220.0)),
            InputEvent::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, 500.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Trackpad,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    for step in 5..15 {
        render(&ctx, &mut app, step, vec![]);
    }
    let reading = render(&ctx, &mut app, 15, vec![]);
    let follow = reading
        .iter()
        .find(|(text, _)| text.starts_with("Follow latest"))
        .expect("reading older output offers return control")
        .1;
    app.agent.cli_chat.active_mut().turns[0].reply = text(100);
    let grown = render(&ctx, &mut app, 16, vec![]);
    let paragraphs = |labels: &[(String, Pos2)]| {
        labels
            .iter()
            .filter(|(s, _)| s.starts_with("Paragraph"))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(paragraphs(&reading), paragraphs(&grown));
    for (step, pressed) in [(17, true), (18, false)] {
        render(
            &ctx,
            &mut app,
            step,
            vec![
                InputEvent::PointerMoved(follow),
                InputEvent::PointerButton {
                    pos: follow,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    for step in 19..22 {
        render(&ctx, &mut app, step, vec![]);
    }
    let latest = render(&ctx, &mut app, 22, vec![]);
    assert!(!latest.iter().any(|(s, _)| s.starts_with("Follow latest")));
    assert!(latest.iter().any(|(s, _)| s.contains("Paragraph 99")));
}
