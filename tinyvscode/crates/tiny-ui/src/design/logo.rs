//! The app's mark: the Octocode octopus robot of the icon, in one color.
//!
//! The shapes and numbers are those of `scripts/make-icon.py`, on its 1024-unit grid. The mark
//! is a silhouette in `ink` (the head and the tentacles) with the round glasses cut out in
//! `paper`, the color behind it, so a view shows it in its theme's colors. The icon's small
//! parts (ear bolts, brow seam, mouth grille) are left out: at this size and in one color
//! they read as bumps and teeth.

use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Vec2, pos2, vec2};

/// The square of the icon's grid that holds the whole mark: its center and its side. The
/// icon is symmetric about the center's `x`, so the left half mirrors the right.
const FRAME_CENTER: Pos2 = pos2(512.0, 540.0);
const FRAME_SIDE: f32 = 688.0;

/// The right half's tentacles: cubic curves from the body to the tip.
const ARMS: [[Pos2; 4]; 4] = [
    [
        pos2(600.0, 640.0),
        pos2(700.0, 720.0),
        pos2(800.0, 790.0),
        pos2(722.0, 842.0),
    ],
    [
        pos2(540.0, 650.0),
        pos2(552.0, 760.0),
        pos2(610.0, 836.0),
        pos2(548.0, 868.0),
    ],
    [
        pos2(650.0, 580.0),
        pos2(790.0, 560.0),
        pos2(872.0, 470.0),
        pos2(806.0, 392.0),
    ],
    [
        pos2(630.0, 620.0),
        pos2(760.0, 640.0),
        pos2(868.0, 700.0),
        pos2(826.0, 800.0),
    ],
];
/// Half the width of a tentacle at the body and at its tip.
const ARM_BASE: f32 = 36.0;
const ARM_TIP: f32 = 15.0;
/// The straight pieces a tentacle's curve is drawn in.
const STEPS: u16 = 32;

/// The right lens of the glasses. The pupil is a disc in its very middle, with no glint, so
/// both eyes look straight ahead and mirror each other.
const LENS: Pos2 = pos2(616.0, 456.0);

/// The icon's grid laid over a square of the screen.
#[derive(Clone, Copy)]
struct Grid {
    center: Pos2,
    scale: f32,
}

impl Grid {
    /// The point of the grid on the screen: as drawn for `side` `1.0`, mirrored for `-1.0`.
    fn at(self, point: Pos2, side: f32) -> Pos2 {
        let from_center = point - FRAME_CENTER;
        self.center + vec2(from_center.x * side, from_center.y) * self.scale
    }

    fn len(self, units: f32) -> f32 {
        units * self.scale
    }
}

/// Paints the mark as large as fits in `rect`, centered: `ink` for the octopus and `paper`,
/// the color behind `rect`, for its cut-outs. `ink` is opaque, since the shapes overlap.
pub fn mark(painter: &Painter, rect: Rect, ink: Color32, paper: Color32) {
    let grid = Grid {
        center: rect.center(),
        scale: rect.width().min(rect.height()) / FRAME_SIDE,
    };
    if grid.scale <= 0.0 {
        return;
    }
    for side in [1.0, -1.0] {
        for arm in &ARMS {
            tentacle(painter, grid, side, arm, ink);
        }
    }
    // The head: a round dome, wider at the cheeks.
    painter.add(Shape::ellipse_filled(
        grid.at(pos2(512.0, 408.0), 1.0),
        Vec2::new(grid.len(220.0), grid.len(212.0)),
        ink,
    ));
    painter.rect_filled(
        Rect::from_min_max(
            grid.at(pos2(322.0, 470.0), 1.0),
            grid.at(pos2(702.0, 680.0), 1.0),
        ),
        grid.len(104.0),
        ink,
    );
    // The round glasses, and the eyes behind them.
    for side in [1.0, -1.0] {
        let lens = grid.at(LENS, side);
        painter.circle_filled(lens, grid.len(82.0), paper);
        painter.circle_filled(lens, grid.len(44.0), ink);
    }
}

/// One tentacle: a ribbon along `curve` that narrows to a round tip. The ribbon is a mesh,
/// since the painter fills only convex paths; its two long edges fade over one pixel, as the
/// painter's own edges do. Its flat start lies inside the head.
fn tentacle(painter: &Painter, grid: Grid, side: f32, curve: &[Pos2; 4], ink: Color32) {
    let [start, lead, bend, tip] = curve.map(|point| grid.at(point, side));
    let fade = 0.5 / painter.pixels_per_point();
    let mut ribbon = Mesh::default();
    for step in 0..=STEPS {
        // How far along the curve this row is, and how far is left.
        let done = f32::from(step) / f32::from(STEPS);
        let left = 1.0 - done;
        let center = start.to_vec2() * (left * left * left)
            + lead.to_vec2() * (3.0 * left * left * done)
            + bend.to_vec2() * (3.0 * left * done * done)
            + tip.to_vec2() * (done * done * done);
        let along = (lead - start) * (3.0 * left * left)
            + (bend - lead) * (6.0 * left * done)
            + (tip - bend) * (3.0 * done * done);
        let across = along.normalized().rot90();
        let half = grid.len(ARM_BASE + (ARM_TIP - ARM_BASE) * done);
        for (reach, color) in [
            (half + fade, Color32::TRANSPARENT),
            (half - fade, ink),
            (fade - half, ink),
            (-half - fade, Color32::TRANSPARENT),
        ] {
            ribbon.colored_vertex((center + across * reach).to_pos2(), color);
        }
        if step > 0 {
            let row = 4 * u32::from(step);
            for lane in 0..3 {
                ribbon.add_triangle(row - 4 + lane, row - 3 + lane, row + lane);
                ribbon.add_triangle(row - 3 + lane, row + lane + 1, row + lane);
            }
        }
    }
    painter.add(Shape::mesh(ribbon));
    painter.circle_filled(tip, grid.len(ARM_TIP), ink);
}

#[cfg(test)]
mod tests {
    use egui::RawInput;

    use super::*;

    /// The frame is the mark's bounding square: at any size the mark reaches the edges of
    /// the square it is given and no shape leaves it.
    #[test]
    fn the_mark_fills_its_square_and_stays_inside_it() {
        let ctx = crate::typeface::test_context();
        for side in [48.0, super::super::LOGO, 512.0] {
            let slot = Rect::from_min_size(pos2(20.0, 30.0), Vec2::splat(side));
            let mut drawn = Rect::NOTHING;
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                let painter = ui.painter();
                let mut before = 0_usize;
                painter.for_each_shape(|_| before += 1);
                mark(painter, slot, Color32::WHITE, Color32::BLACK);
                let mut at = 0_usize;
                painter.for_each_shape(|shape| {
                    if at >= before {
                        drawn = drawn.union(shape.shape.visual_bounding_rect());
                    }
                    at += 1;
                });
            });
            output.textures_delta.clear();
            assert!(
                slot.expand(1.0).contains_rect(drawn),
                "at {side}: {drawn:?} leaves {slot:?}"
            );
            assert!(
                drawn.width() >= 0.96 * side && drawn.height() >= 0.96 * side,
                "at {side}: {drawn:?} does not fill {slot:?}"
            );
            output.drop_without_applying_deltas();
        }
    }
}
