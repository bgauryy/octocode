use super::*;
use egui::{
    Event, Modifiers, MouseWheelSource, MouseWheelUnit, RawInput, Rect, Sense, TouchPhase, pos2,
    vec2,
};

#[test]
fn custom_surface_consumes_vertical_wheel_once_and_preserves_horizontal() {
    let ctx = crate::typeface::test_context();
    let mut observed = (egui::Vec2::ZERO, 0.0, 0.0, 0.0);
    let mut run = |events| {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0))),
                events,
                ..Default::default()
            },
            |ui| {
                let response = ui.allocate_response(vec2(200.0, 100.0), Sense::hover());
                observed = (
                    ui.input(|i| i.smooth_scroll_delta),
                    take_vertical(ui, &response),
                    take_vertical(ui, &response),
                    ui.input(|i| i.smooth_scroll_delta.x),
                );
            },
        );
        output.textures_delta.clear();
    };
    run(vec![Event::PointerMoved(pos2(30.0, 30.0))]);
    run(vec![Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(7.0, -17.0),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Trackpad,
        modifiers: Modifiers::NONE,
    }]);
    let (before, consumed, second, remaining_x) = observed;
    assert!(before.y < 0.0 && before.x > 0.0);
    assert_eq!(consumed.to_bits(), before.y.to_bits());
    assert_eq!(second.to_bits(), 0.0_f32.to_bits());
    assert_eq!(remaining_x.to_bits(), before.x.to_bits());
}

#[test]
fn custom_surface_does_not_steal_wheel_outside_its_response() {
    let ctx = crate::typeface::test_context();
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0))),
            events: vec![Event::PointerMoved(pos2(250.0, 150.0))],
            ..Default::default()
        },
        |ui| {
            let response = ui.allocate_response(vec2(100.0, 100.0), Sense::hover());
            ui.input_mut(|i| i.smooth_scroll_delta.y = -17.0);
            assert_eq!(take_vertical(ui, &response).to_bits(), 0.0_f32.to_bits());
            assert_eq!(
                ui.input(|i| i.smooth_scroll_delta.y).to_bits(),
                (-17.0_f32).to_bits()
            );
        },
    );
    output.textures_delta.clear();
}

#[test]
fn overflow_keeps_a_visible_thumb_and_reserves_its_gutter() {
    let ctx = crate::typeface::test_context();
    crate::design::apply(&ctx, crate::design::TEXT);
    let style = ctx.global_style();
    let scroll = &style.spacing.scroll;
    assert!(scroll.dormant_handle_opacity > 0.0);
    assert!(scroll.floating_allocated_width >= scroll.bar_width);
    assert!(scroll.handle_min_length >= crate::design::ROW);
    assert!(!scroll.kinetic.rubber_band);
}
