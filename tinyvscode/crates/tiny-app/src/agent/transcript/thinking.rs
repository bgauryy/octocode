//! A single disclosure stays in place while public reasoning arrives and after the turn ends.
use egui::{Color32, Sense, TextStyle, Ui, Vec2, WidgetInfo, collapsing_header::CollapsingState};

use crate::shell::smoke::publish_button;
use tiny_ui::{design, theme::mix};

/// The room between the reasoning's words and its thinking wave.
const WAVE_GAP: f32 = 4.0 * design::UNIT;

pub(super) fn show(
    ui: &mut Ui,
    scroll_id: egui::Id,
    active: bool,
    (muted, text): (Color32, Color32),
    wave: (Color32, Color32),
    body: impl FnOnce(&mut Ui),
) {
    let id = ui.make_persistent_id("public-reasoning");
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, false);
    let title = if active {
        "Thinking…"
    } else {
        "Reasoning summary"
    };
    let ink = mix(muted, text, 0.36);
    let font = TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(title.to_owned(), font, ink);
    let indent = super::GUTTER;
    ui.spacing_mut().indent = indent;
    // While the agent thinks, its wave pulses after the words, a clear gap apart, so the
    // band of light crossing the words and the wave read as two marks.
    let wave_room = if active {
        design::loader::THINKING_WAVE_WIDTH + WAVE_GAP
    } else {
        0.0
    };
    let size = Vec2::new(
        (galley.size().x + indent + 2.0 * design::UNIT + wave_room).min(ui.available_width()),
        galley.size().y.max(design::ROW),
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        state.toggle(ui);
        super::scroll::inspect(ui, scroll_id, id, state.is_open());
        if state.is_open() {
            response.scroll_to_me(Some(egui::Align::Min));
        }
    }
    response.widget_info(|| {
        WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), state.is_open(), title)
    });
    publish_button(ui.ctx(), "Reasoning summary", rect);
    if ui.is_rect_visible(rect) {
        if active {
            let frame = ui.ctx().cumulative_frame_nr();
            ui.data_mut(|d| d.insert_temp(scroll_id.with("visible-thinking"), frame));
        }
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, design::RADIUS, design::hover_fill(ui));
        }
        design::focus_ring(ui, &response);
        let center = egui::pos2(rect.left() + indent / 2.0, rect.center().y);
        design::chevron(ui, center, state.is_open(), ink);
        let pos = egui::pos2(
            rect.left() + indent,
            rect.center().y - galley.size().y * 0.5,
        );
        let line = egui::Rect::from_min_size(pos, galley.size()).intersect(rect);
        let after = line.right() + WAVE_GAP;
        design::loader::text_sweep(ui, pos, &galley, line, (ink, text), active);
        if active {
            let cell = egui::Rect::from_min_size(
                egui::pos2(after, rect.center().y - design::ICON / 2.0),
                Vec2::new(design::loader::THINKING_WAVE_WIDTH, design::ICON),
            )
            .intersect(rect);
            design::loader::thinking_wave_in(ui, cell, wave, true);
        }
    }
    state.show_body_indented(&response, ui, |ui| {
        ui.add_space(design::UNIT);
        body(ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

    #[test]
    fn live_disclosure_remains_open_through_new_chunks_and_completion() {
        let ctx = tiny_ui::typeface::test_context();
        ctx.global_style_mut(|style| style.animation_time = 0.0);
        let render = |active, body: &str, events| {
            let output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(280.0, 240.0))),
                    events,
                    ..RawInput::default()
                },
                |ui| {
                    show(
                        ui,
                        ui.make_persistent_id("chat"),
                        active,
                        (Color32::GRAY, Color32::WHITE),
                        (Color32::BLUE, Color32::LIGHT_BLUE),
                        |ui| {
                            ui.label(body);
                        },
                    );
                },
            );
            let painted = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) => Some((
                        t.galley.text().to_owned(),
                        t.visual_bounding_rect().center(),
                    )),
                    _ => None,
                })
                .collect::<Vec<_>>();
            output.drop_without_applying_deltas();
            painted
        };
        let rows = render(true, "First detail", vec![]);
        let pos = rows.iter().find(|(text, _)| text == "Thinking…").unwrap().1;
        assert!(!rows.iter().any(|(text, _)| text == "First detail"));
        for pressed in [true, false] {
            render(
                true,
                "First detail",
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        let detail = "First detail. Last shared detail.";
        for active in [true, false] {
            let rows = render(active, detail, vec![]);
            assert!(rows.iter().any(|(text, _)| text == detail));
            let title = if active {
                "Thinking…"
            } else {
                "Reasoning summary"
            };
            assert!(rows.iter().any(|(text, _)| text == title));
        }
    }
}
