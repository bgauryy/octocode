//! Box-drawing glyphs that are not plain arms: diagonals, dashed lines and rounded corners.

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke};

use super::lines::Pen;
use super::specs::{
    Arms, MODE_ARC, MODE_BACKSLASH, MODE_CROSS, MODE_DASH2, MODE_DASH3, MODE_DASH4, MODE_SLASH,
};

/// Paints a glyph whose mode is a special shape. Returns `false` for plain arms.
pub(super) fn paint_shape(pen: &Pen, arms: Arms) -> bool {
    let (painter, rect, fg, light) = (pen.painter, pen.rect, pen.fg, pen.light);
    match arms.mode {
        MODE_SLASH => {
            painter.line_segment(
                [
                    Pos2::new(rect.left(), rect.bottom()),
                    Pos2::new(rect.right(), rect.top()),
                ],
                Stroke::new(light, fg),
            );
        }
        MODE_BACKSLASH => {
            painter.line_segment(
                [
                    Pos2::new(rect.left(), rect.top()),
                    Pos2::new(rect.right(), rect.bottom()),
                ],
                Stroke::new(light, fg),
            );
        }
        MODE_CROSS => {
            let stroke = Stroke::new(light, fg);
            painter.line_segment(
                [
                    Pos2::new(rect.left(), rect.bottom()),
                    Pos2::new(rect.right(), rect.top()),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(rect.left(), rect.top()),
                    Pos2::new(rect.right(), rect.bottom()),
                ],
                stroke,
            );
        }
        MODE_DASH2 | MODE_DASH3 | MODE_DASH4 => {
            let dashes = match arms.mode {
                MODE_DASH2 => 2,
                MODE_DASH3 => 3,
                _ => 4,
            };
            let w = if arms.right == 2 || arms.up == 2 {
                pen.heavy
            } else {
                light
            };
            if arms.right > 0 {
                paint_dashed_h(painter, rect, pen.cy, w, dashes, fg);
            } else {
                paint_dashed_v(painter, rect, pen.cx, w, dashes, fg);
            }
        }
        MODE_ARC => paint_arc_corner(pen, arms.right > 0, arms.down > 0),
        _ => return false,
    }
    true
}

fn paint_dashed_h(painter: &Painter, rect: Rect, cy: f32, thickness: f32, n: u8, fg: Color32) {
    let step = rect.width() / f32::from(n);
    let dash = step * 0.65;
    let pad = (step - dash) * 0.5;
    for i in 0..n {
        let x0 = rect.left() + f32::from(i) * step + pad;
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(x0, cy - thickness * 0.5),
                Pos2::new(x0 + dash, cy + thickness * 0.5),
            ),
            0.0,
            fg,
        );
    }
}

fn paint_dashed_v(painter: &Painter, rect: Rect, cx: f32, thickness: f32, n: u8, fg: Color32) {
    let step = rect.height() / f32::from(n);
    let dash = step * 0.65;
    let pad = (step - dash) * 0.5;
    for i in 0..n {
        let y0 = rect.top() + f32::from(i) * step + pad;
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(cx - thickness * 0.5, y0),
                Pos2::new(cx + thickness * 0.5, y0 + dash),
            ),
            0.0,
            fg,
        );
    }
}

/// A rounded corner (`╭╮╯╰`): a quarter circle joining the edge midpoints of the arms that
/// point `right` (else left) and `down` (else up), drawn with the light stroke.
fn paint_arc_corner(pen: &Pen, right: bool, down: bool) {
    let (rect, cx, cy) = (pen.rect, pen.cx, pen.cy);
    let r = (rect.width().min(rect.height()) * 0.45).max(1.0);
    let x_edge = if right { rect.right() } else { rect.left() };
    let y_edge = if down { rect.bottom() } else { rect.top() };
    let dir_x = if right { 1.0 } else { -1.0 };
    let dir_y = if down { 1.0 } else { -1.0 };
    let arc_center = Pos2::new(cx + dir_x * r, cy + dir_y * r);

    let mut pts = Vec::with_capacity(10);
    pts.push(Pos2::new(x_edge, cy));
    let steps: u8 = 6;
    for s in 0..=steps {
        let t = (f32::from(s) / f32::from(steps)) * std::f32::consts::FRAC_PI_2;
        let px = arc_center.x - dir_x * r * t.sin();
        let py = arc_center.y - dir_y * r * t.cos();
        pts.push(Pos2::new(px, py));
    }
    pts.push(Pos2::new(cx, y_edge));
    pen.painter
        .add(Shape::line(pts, Stroke::new(pen.light, pen.fg)));
}
