//! Crisp, theme-aware vector marks shared across views and shown in the design gallery.
//!
//! Each mark draws through `egui::Painter` with the caller's color and matches the stroke
//! weight of the codicons beside it.

use egui::{
    Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2, vec2,
};

use super::GLYPH_STROKE;

/// Status mark for a step in an agent plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepMark {
    Done,
    Active,
    Pending,
    Skipped,
}

/// Paints the Run and Debug triangle without adding a font dependency.
pub fn run(painter: &Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    painter.add(Shape::closed_line(
        vec![
            c + vec2(-5.0, -7.0),
            c + vec2(7.0, 0.0),
            c + vec2(-5.0, 7.0),
        ],
        Stroke::new(GLYPH_STROKE, color),
    ));
}

/// Breakpoint dot and current-execution arrow in the editor margin.
pub fn breakpoint(
    painter: &Painter,
    rect: Rect,
    color: Color32,
    present: bool,
    verified: bool,
    paused: bool,
) {
    if present {
        if verified {
            painter.circle_filled(rect.center(), 4.5, color);
        } else {
            painter.circle_stroke(rect.center(), 4.5, Stroke::new(GLYPH_STROKE, color));
        }
    }
    if paused {
        run(painter, rect, Color32::from_rgb(230, 181, 30));
    }
}

/// Paints a crisp `[|]` side-by-side split-pane icon inside `rect`.
pub fn split_pane(painter: &Painter, rect: Rect, color: Color32) {
    let box_rect = Rect::from_center_size(rect.center(), Vec2::new(12.5, 10.5));
    let stroke = Stroke::new(1.2, color);
    painter.rect_stroke(box_rect, CornerRadius::same(2), stroke, StrokeKind::Inside);
    painter.vline(box_rect.center().x, box_rect.y_range(), stroke);
}

/// Paints a crisp `^` (maximize) or `v` (restore) chevron inside `rect`.
pub fn chevron(painter: &Painter, rect: Rect, color: Color32, up: bool) {
    let c = rect.center();
    let dx = 4.2;
    let dy = 2.4;
    let (y_tip, y_wings) = if up {
        (c.y - dy, c.y + dy)
    } else {
        (c.y + dy, c.y - dy)
    };
    let stroke = Stroke::new(1.4, color);
    painter.line_segment(
        [Pos2::new(c.x - dx, y_wings), Pos2::new(c.x, y_tip)],
        stroke,
    );
    painter.line_segment(
        [Pos2::new(c.x, y_tip), Pos2::new(c.x + dx, y_wings)],
        stroke,
    );
}

/// Paints a crisp `>_` terminal badge inside `icon_rect`.
pub fn terminal_badge(painter: &Painter, icon_rect: Rect, color: Color32) {
    let stroke = Stroke::new(1.1, color);
    painter.rect_stroke(icon_rect, CornerRadius::same(2), stroke, StrokeKind::Inside);
    let cy = icon_rect.center().y;
    let lx = icon_rect.left() + 2.8;
    painter.line_segment([Pos2::new(lx, cy - 2.3), Pos2::new(lx + 2.5, cy)], stroke);
    painter.line_segment([Pos2::new(lx + 2.5, cy), Pos2::new(lx, cy + 2.3)], stroke);
    painter.hline((lx + 3.8)..=(icon_rect.right() - 2.6), cy + 2.3, stroke);
}

/// Paints a crisp upward send arrow centered inside `rect`.
pub fn send_arrow(painter: &Painter, rect: Rect, color: Color32) {
    let center = rect.center();
    let stroke = Stroke::new(GLYPH_STROKE, color);
    let top = center - vec2(0.0, 4.0);
    painter.line_segment([top, center + vec2(0.0, 5.0)], stroke);
    painter.line_segment([top, center + vec2(-4.0, 0.0)], stroke);
    painter.line_segment([top, center + vec2(4.0, 0.0)], stroke);
}

/// Paints a solid rounded stop square centered inside `rect`.
pub fn stop_square(painter: &Painter, rect: Rect, color: Color32) {
    painter.rect_filled(
        Rect::from_center_size(rect.center(), Vec2::splat(8.0)),
        2,
        color,
    );
}

/// Paints an archive tray inside `rect`: with a lid when archiving (`restore == false`), or
/// with an upward arrow when restoring (`restore == true`).
pub fn archive_arrow(painter: &Painter, rect: Rect, color: Color32, restore: bool) {
    let stroke = Stroke::new(GLYPH_STROKE, color);
    let c = rect.center();
    let tray = Rect::from_center_size(c + vec2(0.0, 2.5), vec2(12.0, 7.0));
    painter.rect_stroke(tray, 1, stroke, StrokeKind::Inside);
    if restore {
        let tip = pos2(c.x, c.y - 6.0);
        painter.line_segment([tip, c], stroke);
        for x in [-3.0, 3.0] {
            painter.line_segment([tip, tip + vec2(x, 3.0)], stroke);
        }
    } else {
        let lid = Rect::from_center_size(c - vec2(0.0, 2.5), vec2(14.0, 3.0));
        painter.rect_stroke(lid, 1, stroke, StrokeKind::Inside);
        painter.hline(c.x - 2.0..=c.x + 2.0, c.y + 2.0, stroke);
    }
}

/// Paints a plan step status mark centered on `center`.
pub fn step_mark(painter: &Painter, center: Pos2, mark: StepMark, color: Color32) {
    let stroke = Stroke::new(GLYPH_STROKE, color);
    match mark {
        StepMark::Done => {
            painter.add(Shape::line(
                [(-4.5, 0.0), (-1.5, 3.0), (4.5, -3.7)]
                    .map(|(x, y)| center + vec2(x, y))
                    .to_vec(),
                stroke,
            ));
        }
        StepMark::Active => {
            painter.circle_stroke(center, 4.7, stroke);
            painter.circle_filled(center, 1.7, color);
        }
        StepMark::Pending => {
            painter.circle_stroke(center, 4.7, stroke);
        }
        StepMark::Skipped => {
            painter.hline(center.x - 3.8..=center.x + 3.8, center.y, stroke);
        }
    }
}

/// Paints every vector mark in this module side by side for the design gallery.
#[cfg(any(test, feature = "gallery"))]
pub(super) fn gallery_specimens(ui: &mut egui::Ui) {
    type GlyphPaint = fn(&Painter, Rect, Color32);
    super::debug_controls::gallery(ui);
    let ink = ui.visuals().text_color();
    let specs: [(&str, GlyphPaint); 14] = [
        ("Breakpoint", |p, r, c| {
            breakpoint(p, r, c, true, true, true);
        }),
        ("Run and Debug", run),
        ("Split pane", split_pane),
        ("Chevron up", |p, r, c| chevron(p, r, c, true)),
        ("Chevron down", |p, r, c| chevron(p, r, c, false)),
        ("Terminal badge", |p, r, c| {
            let icon = Rect::from_center_size(r.center(), Vec2::new(14.0, 12.0));
            terminal_badge(p, icon, c);
        }),
        ("Send arrow", send_arrow),
        ("Stop square", stop_square),
        ("Archive", |p, r, c| archive_arrow(p, r, c, false)),
        ("Restore", |p, r, c| archive_arrow(p, r, c, true)),
        ("Step done", |p, r, c| {
            step_mark(p, r.center(), StepMark::Done, c);
        }),
        ("Step active", |p, r, c| {
            step_mark(p, r.center(), StepMark::Active, c);
        }),
        ("Step pending", |p, r, c| {
            step_mark(p, r.center(), StepMark::Pending, c);
        }),
        ("Step skipped", |p, r, c| {
            step_mark(p, r.center(), StepMark::Skipped, c);
        }),
    ];
    ui.horizontal_wrapped(|ui| {
        for (tip, paint) in specs {
            let (rect, response) =
                ui.allocate_exact_size(Vec2::splat(super::ICON_BUTTON), egui::Sense::hover());
            paint(ui.painter(), rect, ink);
            response.on_hover_text(tip);
        }
    });
}

#[cfg(test)]
mod tests {
    use egui::RawInput;

    use super::*;

    #[test]
    fn every_vector_glyph_emits_shapes_inside_its_slot() {
        let ctx = crate::typeface::test_context();
        let slot = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::splat(20.0));
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let p = ui.painter();
            let c = Color32::WHITE;
            run(p, slot, c);
            split_pane(p, slot, c);
            chevron(p, slot, c, true);
            chevron(p, slot, c, false);
            terminal_badge(
                p,
                Rect::from_center_size(slot.center(), vec2(14.0, 12.0)),
                c,
            );
            send_arrow(p, slot, c);
            stop_square(p, slot, c);
            archive_arrow(p, slot, c, false);
            archive_arrow(p, slot, c, true);
            for mark in [
                StepMark::Done,
                StepMark::Active,
                StepMark::Pending,
                StepMark::Skipped,
            ] {
                step_mark(p, slot.center(), mark, c);
            }
        });
        output.textures_delta.clear();
        assert!(
            output.shapes.len() >= 18,
            "drew {} shapes",
            output.shapes.len()
        );
    }
}
