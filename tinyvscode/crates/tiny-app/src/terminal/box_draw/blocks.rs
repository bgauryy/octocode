//! Block elements (`U+2580..=U+259F`), Braille patterns (`U+2800..=U+28FF`) and Powerline
//! symbols (`U+E0B0..=U+E0B6`).

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, epaint::PathShape};

/// Quadrants `U+2596..=U+259F`: bit0=UL, bit1=UR, bit2=LL, bit3=LR.
const QUADS: [u8; 10] = [
    0b0100, // 2596 ▖ LL
    0b1000, // 2597 ▗ LR
    0b0001, // 2598 ▘ UL
    0b1101, // 2599 ▙ UL + LL + LR
    0b1001, // 259A ▚ UL + LR
    0b0111, // 259B ▛ UL + UR + LL
    0b1011, // 259C ▜ UL + UR + LR
    0b0010, // 259D ▝ UR
    0x06,   // 259E ▞ UR + LL (0b0110)
    0b1110, // 259F ▟ UR + LL + LR
];

/// Unicode Braille bit layout:
/// bit 0: (col 0, row 0), bit 1: (col 0, row 1), bit 2: (col 0, row 2),
/// bit 3: (col 1, row 0), bit 4: (col 1, row 1), bit 5: (col 1, row 2),
/// bit 6: (col 0, row 3), bit 7: (col 1, row 3).
const DOTS: [(u8, u8); 8] = [
    (0, 0),
    (0, 1),
    (0, 2),
    (1, 0),
    (1, 1),
    (1, 2),
    (0, 3),
    (1, 3),
];

/// `U+2580 + idx`.
pub(super) fn paint_block_element(painter: &Painter, rect: Rect, idx: u8, fg: Color32) {
    let (left, right, top, bottom) = (rect.left(), rect.right(), rect.top(), rect.bottom());
    let (width, height) = (rect.width(), rect.height());
    let (mid_x, mid_y) = (rect.center().x, rect.center().y);
    let fill = |min: Pos2, max: Pos2| {
        painter.rect_filled(Rect::from_min_max(min, max), 0.0, fg);
    };

    match idx {
        // ▀ Upper half block
        0x00 => fill(Pos2::new(left, top), Pos2::new(right, mid_y)),
        // ▁..█ Lower 1/8..8/8 blocks (U+2581..=U+2588)
        0x01..=0x08 => {
            let frac = f32::from(idx) / 8.0;
            fill(
                Pos2::new(left, bottom - height * frac),
                Pos2::new(right, bottom),
            );
        }
        // ▉..▏ Left 7/8..1/8 blocks (U+2589..=U+258F)
        0x09..=0x0F => {
            let eighths = f32::from(0x10 - idx);
            fill(
                Pos2::new(left, top),
                Pos2::new(left + width * (eighths / 8.0), bottom),
            );
        }
        // ▐ Right half block
        0x10 => fill(Pos2::new(mid_x, top), Pos2::new(right, bottom)),
        // ░▒▓ Light / medium / dark shades
        0x11..=0x13 => {
            let alpha = match idx {
                0x11 => 0.25,
                0x12 => 0.50,
                _ => 0.75,
            };
            painter.rect_filled(rect, 0.0, fg.gamma_multiply(alpha));
        }
        // ▔ Upper 1/8 block
        0x14 => fill(Pos2::new(left, top), Pos2::new(right, top + height / 8.0)),
        // ▕ Right 1/8 block
        0x15 => fill(
            Pos2::new(right - width / 8.0, top),
            Pos2::new(right, bottom),
        ),
        // ▖..▟ Quadrants (U+2596..=U+259F)
        0x16..=0x1F => {
            let mask = QUADS[usize::from(idx - 0x16)];
            if mask & 0b0001 != 0 {
                fill(Pos2::new(left, top), Pos2::new(mid_x, mid_y));
            }
            if mask & 0b0010 != 0 {
                fill(Pos2::new(mid_x, top), Pos2::new(right, mid_y));
            }
            if mask & 0b0100 != 0 {
                fill(Pos2::new(left, mid_y), Pos2::new(mid_x, bottom));
            }
            if mask & 0b1000 != 0 {
                fill(Pos2::new(mid_x, mid_y), Pos2::new(right, bottom));
            }
        }
        _ => {}
    }
}

/// `U+2800 + mask`: one dot per set bit.
pub(super) fn paint_braille(painter: &Painter, rect: Rect, mask: u8, fg: Color32) {
    if mask == 0 {
        return;
    }
    let radius = (rect.width() * 0.14)
        .min(rect.height() * 0.085)
        .clamp(0.85, 2.2);
    let xs = [
        rect.left() + rect.width() * 0.28,
        rect.left() + rect.width() * 0.72,
    ];
    let ys = [
        rect.top() + rect.height() * 0.14,
        rect.top() + rect.height() * 0.38,
        rect.top() + rect.height() * 0.62,
        rect.top() + rect.height() * 0.86,
    ];
    for (bit, &(col, row)) in DOTS.iter().enumerate() {
        if (mask >> bit) & 1 != 0 {
            painter.circle_filled(
                Pos2::new(xs[usize::from(col)], ys[usize::from(row)]),
                radius,
                fg,
            );
        }
    }
}

/// `U+E0B0 + idx`: arrows, chevrons and semicircles.
pub(super) fn paint_powerline(painter: &Painter, rect: Rect, idx: u8, fg: Color32) {
    let (left, right, top, bottom) = (rect.left(), rect.right(), rect.top(), rect.bottom());
    let mid_y = rect.center().y;
    let stroke = Stroke::new((rect.width() * 0.12).clamp(1.0, 2.0), fg);

    match idx {
        // E0B0  Solid right arrow
        0 => {
            painter.add(Shape::convex_polygon(
                vec![
                    Pos2::new(left, top),
                    Pos2::new(right, mid_y),
                    Pos2::new(left, bottom),
                ],
                fg,
                Stroke::NONE,
            ));
        }
        // E0B1  Chevron right
        1 => {
            painter.add(Shape::line(
                vec![
                    Pos2::new(left, top),
                    Pos2::new(right, mid_y),
                    Pos2::new(left, bottom),
                ],
                stroke,
            ));
        }
        // E0B2  Solid left arrow
        2 => {
            painter.add(Shape::convex_polygon(
                vec![
                    Pos2::new(right, top),
                    Pos2::new(right, bottom),
                    Pos2::new(left, mid_y),
                ],
                fg,
                Stroke::NONE,
            ));
        }
        // E0B3  Chevron left
        3 => {
            painter.add(Shape::line(
                vec![
                    Pos2::new(right, top),
                    Pos2::new(left, mid_y),
                    Pos2::new(right, bottom),
                ],
                stroke,
            ));
        }
        // E0B4  Right semicircle (filled)
        4 => {
            let pts = semicircle_points(rect, true);
            painter.add(Shape::Path(PathShape::convex_polygon(
                pts,
                fg,
                Stroke::NONE,
            )));
        }
        // E0B5  Right arc (outline)
        5 => {
            let pts = semicircle_points(rect, true);
            painter.add(Shape::line(pts, stroke));
        }
        // E0B6  Left semicircle (filled)
        6 => {
            let pts = semicircle_points(rect, false);
            painter.add(Shape::Path(PathShape::convex_polygon(
                pts,
                fg,
                Stroke::NONE,
            )));
        }
        _ => {}
    }
}

fn semicircle_points(rect: Rect, right_facing: bool) -> Vec<Pos2> {
    let steps: u8 = 12;
    let mut pts = Vec::with_capacity(usize::from(steps) + 1);
    let base_x = if right_facing {
        rect.left()
    } else {
        rect.right()
    };
    let dir = if right_facing { 1.0 } else { -1.0 };
    let rx = rect.width();
    let ry = rect.height() * 0.5;
    let cy = rect.center().y;
    for i in 0..=steps {
        let theta =
            -std::f32::consts::FRAC_PI_2 + (f32::from(i) / f32::from(steps)) * std::f32::consts::PI;
        pts.push(Pos2::new(
            base_x + dir * rx * theta.cos(),
            cy + ry * theta.sin(),
        ));
    }
    pts
}
