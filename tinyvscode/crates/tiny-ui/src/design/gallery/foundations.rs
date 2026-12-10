use egui::{Pos2, Rect, RichText, Sense, StrokeKind, Ui, Vec2};

use crate::{design, icons, theme::Theme};

const SWATCH: f32 = 2.0 * design::BUTTON;

pub(super) fn tokens(ui: &mut Ui, theme: &Theme) {
    type_scale(ui);
    colors(ui, theme);
    radii(ui);
    metrics(ui);
    motion(ui, theme);
    super::section(ui, "Mark");
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(design::LOGO), Sense::hover());
    design::logo::mark(ui.painter(), rect, theme.watermark(), theme.background);
}

pub(super) fn icons(ui: &mut Ui, theme: &Theme) {
    super::section(ui, "Glyphs");
    design::glyphs::gallery_specimens(ui);
    super::section(ui, "Codicons");
    ui.horizontal_wrapped(|ui| {
        for icon in icons::ALL {
            let codepoint = format!("U+{:04X}", icon.chars().next().unwrap_or_default() as u32);
            if ui.add(design::IconButton::new(icon, &codepoint)).clicked() {
                ui.ctx().copy_text(codepoint);
            }
        }
    });
    super::section(ui, "Provider icons");
    ui.horizontal_wrapped(|ui| {
        for program in ["claude", "codex", "cursor-agent", "gemini", "agy"] {
            let label = crate::providers::cli_label(program, Some(program));
            design::status_pill(ui, "", &label, theme.ai);
        }
    });
}

fn metrics(ui: &mut Ui) {
    super::section(ui, "Layout metrics");
    ui.horizontal_wrapped(|ui| {
        for (name, value) in [
            ("Unit", design::UNIT),
            ("Panel padding", f32::from(design::PAD)),
            ("Row", design::ROW),
            ("Title row", design::TAB),
            ("Activity rail", design::RAIL),
        ] {
            ui.label(format!("{name} {value} pt"));
        }
    });
}

fn motion(ui: &mut Ui, theme: &Theme) {
    use design::motion::{DRAWER, PANEL, SMART, SNAP, ease};

    super::section(ui, "Motion");
    let id = ui.make_persistent_id("motion-travel");
    let at_end = ui
        .data(|data| data.get_temp::<bool>(id))
        .unwrap_or_default();
    // Initialize the motion before accepting a click, then show from/to at either end.
    if design::button(
        ui,
        if at_end {
            "Reverse motion"
        } else {
            "Preview motion"
        },
    )
    .clicked()
    {
        ui.data_mut(|data| data.insert_temp(id, !at_end));
        ui.ctx().request_repaint();
    }
    for (label, curve) in [
        ("Control", SNAP),
        ("Panel", PANEL),
        ("Drawer", DRAWER),
        ("View transition", SMART),
    ] {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{label} {:.0} ms", curve.secs * 1_000.0));
            let width = ui
                .available_width()
                .clamp(6.0 * design::UNIT, 26.0 * design::UNIT);
            let (track, response) =
                ui.allocate_exact_size(Vec2::new(width, design::ROW), Sense::hover());
            let progress = ease(ui, id.with(label), at_end, curve);
            let slider = track.shrink2(Vec2::new(design::UNIT, 0.0));
            let x = egui::lerp(slider.x_range(), progress);
            ui.painter()
                .hline(track.x_range(), track.center().y, design::soft_line(ui));
            ui.painter()
                .circle_filled(Pos2::new(x, track.center().y), design::UNIT, theme.accent);
            response.on_hover_text(label);
        });
    }
}

fn type_scale(ui: &mut Ui) {
    super::section(ui, "Type");
    for (name, size) in [
        ("Hero", design::HERO),
        ("Title", design::TITLE),
        ("Text", design::TEXT),
        ("Status", design::STATUS_TEXT),
        ("Small", design::SMALL),
        ("Badge", design::BADGE),
    ] {
        ui.label(RichText::new(format!("{name} {size} · Aa 0123")).size(size));
    }
    ui.label("Inter · Interface");
    ui.label(RichText::new("Hack · fn main() { 0O 1lI }").monospace());
}

fn colors(ui: &mut Ui, theme: &Theme) {
    super::section(ui, "Colors");
    ui.horizontal_wrapped(|ui| {
        for (name, color) in [
            ("background", theme.background),
            ("panel", theme.panel),
            ("raised", design::raised_fill(ui)),
            ("hover", design::hover_fill(ui)),
            ("chosen", design::chosen_fill(ui)),
            ("selected", design::selected_fill(ui)),
            ("border", design::line_color(ui)),
            ("text", theme.text),
            ("weak", theme.weak_text),
            ("accent", theme.accent),
            ("link", theme.link),
            ("added", theme.added),
            ("removed", theme.removed),
            ("modified", theme.modified),
            ("ai", theme.ai),
        ] {
            swatch(ui, name, |ui, rect| {
                ui.painter().rect_filled(rect, design::RADIUS, color);
                ui.painter().rect_stroke(
                    rect,
                    design::RADIUS,
                    design::line(ui),
                    StrokeKind::Inside,
                );
            });
        }
    });
}

fn radii(ui: &mut Ui) {
    super::section(ui, "Radii");
    ui.horizontal_wrapped(|ui| {
        for (name, radius) in [
            ("control", design::RADIUS),
            ("bar", design::RADIUS_LARGE),
            ("card", design::RADIUS_CARD),
            ("bubble", design::RADIUS_BUBBLE),
        ] {
            swatch(ui, name, |ui, rect| {
                ui.painter()
                    .rect_filled(rect, radius, design::raised_fill(ui));
                ui.painter()
                    .rect_stroke(rect, radius, design::line(ui), StrokeKind::Inside);
            });
        }
    });
}

/// A square specimen with its name under it, the name centered on the square.
fn swatch(ui: &mut Ui, name: &str, paint: impl FnOnce(&Ui, Rect)) {
    let size = Vec2::new(SWATCH + 2.0 * design::UNIT, SWATCH + design::ROW);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let square = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.top() + SWATCH / 2.0),
        Vec2::splat(SWATCH),
    );
    paint(ui, square);
    // The names of a row share a baseline: a word is placed by its line, where
    // `paint_centered` would place it by its ink and lift every name with a descender.
    let ink = ui.visuals().weak_text_color();
    let label = design::label_galley(ui, name, design::BADGE, ink, rect.width());
    let line = Rect::from_min_max(
        Pos2::new(rect.left(), rect.bottom() - design::ROW),
        rect.max,
    );
    let pos = line.center() - label.size() / 2.0;
    ui.painter().galley(pos, label, ink);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput, Shape};

    struct Frame {
        button: (String, Pos2),
        marks: [f32; 4],
    }

    fn specimen(reduced: bool) -> impl FnMut(Vec<Event>) -> Frame {
        let ctx = crate::typeface::test_context();
        let theme = Theme::dark();
        let mut tick = 0_u32;
        move |events| {
            let output = ctx.run_ui(
                RawInput {
                    time: Some(f64::from(tick) / 60.0),
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 380.0))),
                    ..RawInput::default()
                },
                |ui| {
                    if reduced {
                        ui.style_mut().animation_time = 0.0;
                    }
                    motion(ui, &theme);
                },
            );
            tick += 1;
            let button = output
                .shapes
                .iter()
                .find_map(|s| {
                    let Shape::Text(text) = &s.shape else {
                        return None;
                    };
                    let label = text.galley.text();
                    matches!(label, "Preview motion" | "Reverse motion")
                        .then(|| (label.to_owned(), text.pos + text.galley.size() / 2.0))
                })
                .expect("motion preview button");
            let marks: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Circle(mark) if mark.fill == theme.accent => Some(mark.center.x),
                    _ => None,
                })
                .collect();
            output.drop_without_applying_deltas();
            Frame {
                button,
                marks: marks.try_into().expect("one marker for each curve"),
            }
        }
    }

    fn click(frame: &mut impl FnMut(Vec<Event>) -> Frame, pos: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(pos), button(true)]);
        frame(vec![button(false)]);
    }

    fn settle(frame: &mut impl FnMut(Vec<Event>) -> Frame) -> Frame {
        // One second at 60 Hz outlasts every displayed motion token.
        for _ in 1..60 {
            frame(vec![]);
        }
        frame(vec![])
    }

    #[test]
    fn preview_and_reverse_move_all_four_markers_and_settle() {
        for reduced in [false, true] {
            let mut frame = specimen(reduced);
            let start = frame(vec![]);
            assert_eq!(start.button.0, "Preview motion");
            click(&mut frame, start.button.1);
            let opening = frame(vec![]);
            assert_eq!(opening.button.0, "Reverse motion");
            let finish = settle(&mut frame);
            let rest = frame(vec![]);
            click(&mut frame, rest.button.1);
            let closing = frame(vec![]);
            assert_eq!(closing.button.0, "Preview motion");
            let returned = settle(&mut frame);
            let instant = reduced || design::motion::reduce_motion_enabled();
            for i in 0..start.marks.len() {
                let (low, high) = (start.marks[i], finish.marks[i]);
                assert!(high > low + design::UNIT);
                assert!((rest.marks[i] - high).abs() < f32::EPSILON);
                assert!((returned.marks[i] - low).abs() < f32::EPSILON);
                if instant {
                    assert!((opening.marks[i] - high).abs() < f32::EPSILON);
                    assert!((closing.marks[i] - low).abs() < f32::EPSILON);
                } else {
                    assert!(low < opening.marks[i] && opening.marks[i] < high);
                    assert!(low < closing.marks[i] && closing.marks[i] < high);
                }
            }
        }
    }
}
