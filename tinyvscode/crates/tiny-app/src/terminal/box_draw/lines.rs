//! Box-drawing lines, corners, tees and crosses: light, heavy and double arms meeting at the
//! cell center.

use eframe::egui::{Color32, Painter, Pos2, Rect};

use super::shapes::paint_shape;
use super::specs::Arms;

/// What one box-drawing glyph is painted with: the cell, its center and stroke widths.
pub(super) struct Pen<'a> {
    pub(super) painter: &'a Painter,
    pub(super) rect: Rect,
    pub(super) fg: Color32,
    pub(super) light: f32,
    pub(super) heavy: f32,
    pub(super) cx: f32,
    pub(super) cy: f32,
}

impl Pen<'_> {
    /// Fills the axis-aligned rectangle from `min` to `max`.
    pub(super) fn fill(&self, min: Pos2, max: Pos2) {
        self.painter
            .rect_filled(Rect::from_min_max(min, max), 0.0, self.fg);
    }

    /// The stroke width of an arm style: heavy for 2, light otherwise.
    fn arm(&self, style: u16) -> f32 {
        if style == 2 { self.heavy } else { self.light }
    }

    /// Half the distance between the two rails of a double line.
    fn gap(&self) -> f32 {
        (self.light * 1.15).max(1.25)
    }
}

pub(super) fn paint_box_drawing(painter: &Painter, rect: Rect, idx: usize, fg: Color32) {
    let arms = Arms::of(idx);
    let light = (rect.width().min(rect.height()) * 0.11).clamp(1.0, 2.5);
    let pen = Pen {
        painter,
        rect,
        fg,
        light,
        heavy: (light * 2.0).max(light + 1.0),
        cx: rect.center().x,
        cy: rect.center().y,
    };
    if paint_shape(&pen, arms) || paint_full_span(&pen, arms) {
        return;
    }
    paint_single_arms(&pen, arms);
    paint_double_arms(&pen, arms);
}

/// Straight full-span single lines can be drawn as one clean segment so endpoints overlap
/// flush with neighbors. Returns whether `arms` was one.
fn paint_full_span(pen: &Pen, arms: Arms) -> bool {
    let Arms {
        up,
        right,
        down,
        left,
        ..
    } = arms;
    let (rect, cx, cy) = (pen.rect, pen.cx, pen.cy);
    if up == 0 && down == 0 && left == right && (left == 1 || left == 2) {
        let h = pen.arm(left);
        pen.fill(
            Pos2::new(rect.left(), cy - h * 0.5),
            Pos2::new(rect.right(), cy + h * 0.5),
        );
        return true;
    }
    if left == 0 && right == 0 && up == down && (up == 1 || up == 2) {
        let w = pen.arm(up);
        pen.fill(
            Pos2::new(cx - w * 0.5, rect.top()),
            Pos2::new(cx + w * 0.5, rect.bottom()),
        );
        return true;
    }
    false
}

/// Light and heavy arms, each from its edge to the center, capped by the widest of them.
fn paint_single_arms(pen: &Pen, arms: Arms) {
    let Arms {
        up,
        right,
        down,
        left,
        ..
    } = arms;
    let (rect, cx, cy, gap) = (pen.rect, pen.cx, pen.cy, pen.gap());
    // Center cap scale for single/heavy arms meeting at the center.
    let max_single = [up, right, down, left]
        .into_iter()
        .filter(|&s| s == 1 || s == 2)
        .max()
        .unwrap_or(0);
    let cap_half = if max_single > 0 {
        pen.arm(max_single) * 0.5
    } else {
        0.0
    };

    if up == 1 || up == 2 {
        let w = pen.arm(up);
        let y_end = if down == 3 { cy - gap } else { cy + cap_half };
        pen.fill(
            Pos2::new(cx - w * 0.5, rect.top()),
            Pos2::new(cx + w * 0.5, y_end),
        );
    }
    if down == 1 || down == 2 {
        let w = pen.arm(down);
        let y_start = if up == 3 { cy + gap } else { cy - cap_half };
        pen.fill(
            Pos2::new(cx - w * 0.5, y_start),
            Pos2::new(cx + w * 0.5, rect.bottom()),
        );
    }
    if left == 1 || left == 2 {
        let h = pen.arm(left);
        let x_end = if right == 3 { cx - gap } else { cx + cap_half };
        pen.fill(
            Pos2::new(rect.left(), cy - h * 0.5),
            Pos2::new(x_end, cy + h * 0.5),
        );
    }
    if right == 1 || right == 2 {
        let h = pen.arm(right);
        let x_start = if left == 3 { cx + gap } else { cx - cap_half };
        pen.fill(
            Pos2::new(x_start, cy - h * 0.5),
            Pos2::new(rect.right(), cy + h * 0.5),
        );
    }
}

/// Where a double rail ends toward the center. `positive` is a rail of the up or left arm,
/// which runs toward larger coordinates. With a double side arm it stops at the crossing
/// rail; otherwise it reaches past the center unless the opposite arm continues it.
fn rail_end(
    center: f32,
    positive: bool,
    side_double: bool,
    opposite_double: bool,
    pen: &Pen,
) -> f32 {
    let (gap, half) = (pen.gap(), pen.light * 0.5);
    let reach = half.max(if opposite_double { 0.0 } else { gap + half });
    match (side_double, positive) {
        (true, true) => center - gap + half,
        (true, false) => center + gap - half,
        (false, true) => center + reach,
        (false, false) => center - reach,
    }
}

/// Double arms (`3`): two parallel rails at `±gap` from center, trimmed neatly at corners/tees.
fn paint_double_arms(pen: &Pen, arms: Arms) {
    let Arms {
        up,
        right,
        down,
        left,
        ..
    } = arms;
    let (rect, cx, cy, gap) = (pen.rect, pen.cx, pen.cy, pen.gap());
    let half = pen.light * 0.5;
    if up == 3 {
        let y_left = rail_end(cy, true, left == 3, down == 3, pen);
        let y_right = rail_end(cy, true, right == 3, down == 3, pen);
        pen.fill(
            Pos2::new(cx - gap - half, rect.top()),
            Pos2::new(cx - gap + half, y_left),
        );
        pen.fill(
            Pos2::new(cx + gap - half, rect.top()),
            Pos2::new(cx + gap + half, y_right),
        );
    }
    if down == 3 {
        let y_left = rail_end(cy, false, left == 3, up == 3, pen);
        let y_right = rail_end(cy, false, right == 3, up == 3, pen);
        pen.fill(
            Pos2::new(cx - gap - half, y_left),
            Pos2::new(cx - gap + half, rect.bottom()),
        );
        pen.fill(
            Pos2::new(cx + gap - half, y_right),
            Pos2::new(cx + gap + half, rect.bottom()),
        );
    }
    if left == 3 {
        let x_top = rail_end(cx, true, up == 3, right == 3, pen);
        let x_bot = rail_end(cx, true, down == 3, right == 3, pen);
        pen.fill(
            Pos2::new(rect.left(), cy - gap - half),
            Pos2::new(x_top, cy - gap + half),
        );
        pen.fill(
            Pos2::new(rect.left(), cy + gap - half),
            Pos2::new(x_bot, cy + gap + half),
        );
    }
    if right == 3 {
        let x_top = rail_end(cx, false, up == 3, left == 3, pen);
        let x_bot = rail_end(cx, false, down == 3, left == 3, pen);
        pen.fill(
            Pos2::new(x_top, cy - gap - half),
            Pos2::new(rect.right(), cy - gap + half),
        );
        pen.fill(
            Pos2::new(x_bot, cy + gap - half),
            Pos2::new(rect.right(), cy + gap + half),
        );
    }
}
