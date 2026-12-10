//! Public thinking summaries open by default; each block remembers an explicit collapse.
use egui::{Color32, Id, Rect, Sense, TextStyle, Ui, Vec2, collapsing_header::CollapsingState};

use crate::shell::smoke::publish_button;
use tiny_ui::{
    design,
    theme::{mix, tint},
};

/// The room between the header's words and the thinking wave, and before the seconds.
const WAVE_GAP: f32 = 2.0 * design::UNIT;

/// The whole text of a block of reasoning, its retained pages included: what Copy copies.
pub(super) fn raw(segments: &[crate::agent::acp::ChatEntry]) -> String {
    segments
        .iter()
        .filter_map(crate::agent::acp::ChatEntry::text_segment)
        .collect()
}

pub(super) fn show(
    ui: &mut Ui,
    scroll_id: Id,
    active: bool,
    (muted, text): (Color32, Color32),
    wave: (Color32, Color32),
    raw: &str,
    body: impl FnOnce(&mut Ui),
) {
    let id = ui.make_persistent_id("public-reasoning");
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, true);
    let elapsed = super::clock::seconds(ui, id, active);
    let title = match (active, elapsed) {
        (true, _) => "Thinking…".to_owned(),
        (false, Some(secs)) => format!("Thought for {}", super::clock::label(secs)),
        (false, None) => "Reasoning summary".to_owned(),
    };
    let ink = mix(muted, text, 0.36);
    let small = TextStyle::Small.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(title.clone(), small.clone(), ink);
    // The live seconds in figures of one width, so the header does not shake as they tick.
    let clock = (active && elapsed.is_some()).then(|| {
        let font = egui::FontId::monospace(small.size);
        let secs = super::clock::label(elapsed.unwrap_or_default());
        ui.painter().layout_no_wrap(secs, font, muted)
    });
    let indent = super::GUTTER;
    ui.spacing_mut().indent = indent;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), galley.size().y.max(design::ROW)),
        Sense::click(),
    );
    if response.clicked() {
        state.toggle(ui);
        super::scroll::inspect(ui, scroll_id, id, state.is_open());
        if state.is_open() {
            response.scroll_to_me(Some(egui::Align::Min));
        }
    }
    design::disclosure_info(ui, &response, &title, state.is_open());
    publish_button(ui.ctx(), "Reasoning summary", rect);
    if ui.is_rect_visible(rect) {
        if active {
            let frame = ui.ctx().cumulative_frame_nr();
            ui.data_mut(|d| d.insert_temp(scroll_id.with("visible-thinking"), frame));
            // The seconds tick once a second; the wave asks for its own frames.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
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
        let line = Rect::from_min_size(pos, galley.size()).intersect(rect);
        let mut after = line.right() + WAVE_GAP;
        // While it thinks, a band of the wave's colour sweeps the words: the row reads as live.
        design::loader::text_sweep(ui, pos, &galley, line, (ink, wave.1), active);
        if active {
            let cell = Rect::from_min_size(
                egui::pos2(after, rect.center().y - design::ICON / 2.0),
                Vec2::new(design::loader::THINKING_WAVE_WIDTH, design::ICON),
            )
            .intersect(rect);
            design::loader::thinking_wave_in(ui, cell, wave, true);
            after = cell.right() + WAVE_GAP;
        }
        if let Some(clock) = clock {
            let pos = egui::pos2(after, rect.center().y - clock.size().y * 0.5);
            ui.painter().with_clip_rect(rect).galley(pos, clock, muted);
        }
    }
    let shown = state.show_body_indented(&response, ui, |ui| {
        summary(ui, id, raw, (ink, muted), body);
    });
    if let Some(shown) = shown {
        // The reasoning hangs from a violet rule, the agent's own color, a step from the panel.
        let body = shown.response.rect;
        let x = body.left() - indent / 2.0;
        design::tone_rule(ui, x, body.y_range(), tint(wave.1, 110));
    }
}

fn summary(
    ui: &mut Ui,
    id: Id,
    raw: &str,
    (ink, muted): (Color32, Color32),
    body: impl FnOnce(&mut Ui),
) {
    ui.add_space(design::UNIT);
    design::well(ui).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let font = TextStyle::Small.resolve(ui.style());
        ui.style_mut().text_styles.insert(TextStyle::Body, font);
        ui.visuals_mut().override_text_color = Some(ink);
        body(ui);
        if !raw.is_empty() {
            copy(ui, id, raw, muted);
        }
    });
}

/// Copy the whole reasoning, with the shared "Copied" confirmation.
fn copy(ui: &mut Ui, id: Id, raw: &str, muted: Color32) {
    let feedback = id.with("copy-confirmation");
    let copied = design::motion::flashing(ui, feedback);
    let (glyph, label) = if copied {
        (tiny_ui::icons::CHECK, "Copied")
    } else {
        (tiny_ui::icons::FILES, "Copy")
    };
    let button = super::action(ui, &format!("{glyph}  {label}"), muted)
        .on_hover_text("Copy the reasoning as Markdown");
    if button.clicked() {
        design::motion::flash(ui, feedback);
        ui.ctx().copy_text(raw.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

    #[test]
    fn thinking_opens_by_default_and_remembers_collapse_through_completion() {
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
                        "",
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
        assert!(rows.iter().any(|(text, _)| text == "First detail"));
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
            assert!(!rows.iter().any(|(text, _)| text == detail));
            // Seen live, a finished block says how long it thought.
            let title = if active {
                "Thinking…"
            } else {
                "Thought for "
            };
            assert!(rows.iter().any(|(text, _)| text.starts_with(title)));
        }
    }
}
