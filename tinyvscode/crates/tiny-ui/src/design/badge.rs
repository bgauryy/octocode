//! Pills: the count badge (a number, a circle for one digit; on the rail, on list headings
//! and on panel tabs) and the tag (a word: a commit's branch, a plugin's badge). One place
//! sets their geometry, so a number or a word sits in the middle of every pill at every
//! display scale.

use egui::{Color32, CornerRadius, Pos2, Rect, Response, Sense, Ui, Vec2};

use super::{BADGE_HEIGHT, PILL, PILL_HEIGHT, SMALL, UNIT, label_galley};
use crate::theme::mix;

/// The share of a tag's tone in its fill: a wash the theme's text still reads on.
const TAG_WASH: f32 = 0.16;
/// The room at each side of a tag's word.
const TAG_PAD: f32 = 1.5 * UNIT;

/// Paints `text` in a badge whose right edge is at `right`, centered on `y`. `colors` are
/// the fill and the text; `ring` is drawn one point around the badge to part it from what it
/// overlaps. Returns the badge's rectangle.
///
/// The badge is laid out in whole pixels: its height, its side padding and the text's place
/// are all on the pixel grid, with equal room left and right of the text, because a glyph is
/// drawn on that grid and half a pixel of rounding is what makes a number look off-center.
/// The text is centered by its advance width across, and by the height of a digit down, so
/// `1`, `8` and `99+` all sit on the same line in the middle.
pub fn count_badge(
    ui: &Ui,
    right: f32,
    y: f32,
    (text, size): (&str, f32),
    (fill, ink): (Color32, Color32),
    ring: Option<Color32>,
) -> Rect {
    let scale = ui.ctx().pixels_per_point();
    let px = |points: f32| (points * scale).round();
    let galley = label_galley(ui, text, size, ink, f32::INFINITY);
    // A digit's ink, top to bottom, at this size: the same for every count.
    let digit = label_galley(ui, "0", size, ink, f32::INFINITY).mesh_bounds;

    let text_w = (galley.size().x * scale).ceil();
    // An even height has a pixel-exact middle.
    let height = 2.0 * (px(BADGE_HEIGHT) / 2.0).round();
    let mut width = (text_w + 2.0 * px(UNIT)).max(height);
    if (width - text_w) % 2.0 != 0.0 {
        width += 1.0;
    }
    let left = px(right) - width;
    let top = px(y) - height / 2.0;
    let rect = Rect::from_min_max(
        Pos2::new(left / scale, top / scale),
        Pos2::new((left + width) / scale, (top + height) / scale),
    );
    if let Some(ring) = ring {
        ui.painter()
            .rect_filled(rect.expand(1.0), CornerRadius::same(PILL + 1), ring);
    }
    ui.painter()
        .rect_filled(rect, CornerRadius::same(PILL), fill);

    let digit_h = px(digit.height());
    let text_left = left + (width - text_w) / 2.0;
    let digit_top = top + ((height - digit_h) / 2.0).floor();
    let pos = Pos2::new(text_left / scale, digit_top / scale - digit.top());
    ui.painter().galley(pos, galley, ink);
    rect
}

/// The fill of a [`tag`] of `tone` on a panel.
pub fn tag_fill(ui: &Ui, tone: Color32) -> Color32 {
    mix(ui.visuals().panel_fill, tone, TAG_WASH)
}

/// Paints `text` as a tag: a word in a pill with its left edge at `left`, centered on `y`
/// and no wider than `max_width` (a longer word ends in an ellipsis). `colors` are the fill
/// and the text. Returns the tag's rectangle, so what follows can go to its right.
///
/// The pill is laid out in whole pixels, as [`count_badge`] is, and the word is centered by
/// its line, not its ink, so `main` and `page` sit on one baseline.
pub fn tag(
    ui: &Ui,
    left: f32,
    y: f32,
    text: &str,
    (fill, ink): (Color32, Color32),
    max_width: f32,
) -> Rect {
    let scale = ui.ctx().pixels_per_point();
    let snap = |points: f32| (points * scale).round() / scale;
    let galley = label_galley(ui, text, SMALL, ink, (max_width - 2.0 * TAG_PAD).max(0.0));
    let width = snap(galley.size().x + 2.0 * TAG_PAD);
    let rect = Rect::from_min_size(
        Pos2::new(snap(left), snap(y - PILL_HEIGHT / 2.0)),
        Vec2::new(width, PILL_HEIGHT),
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(PILL), fill);
    let pos = Pos2::new(
        snap(rect.left() + TAG_PAD),
        snap(rect.center().y - galley.size().y / 2.0),
    );
    ui.painter().galley(pos, galley, ink);
    rect
}

/// Adds a [`tag`] to a layout: takes its room and paints it there.
pub fn tag_label(ui: &mut Ui, text: &str, colors: (Color32, Color32)) -> Response {
    let galley = label_galley(ui, text, SMALL, colors.1, f32::INFINITY);
    let size = Vec2::new(galley.size().x + 2.0 * TAG_PAD, PILL_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        tag(
            ui,
            rect.left(),
            rect.center().y,
            text,
            colors,
            f32::INFINITY,
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use egui::{RawInput, Shape};

    use super::*;

    /// A tag is a pill around its word: the word inside it, the same baseline for every
    /// word, and an ellipsis rather than an overflow when the room is short.
    #[test]
    fn a_tag_holds_its_word_on_one_baseline_and_never_exceeds_its_room() {
        let ctx = crate::typeface::test_context();
        let mut rects = Vec::new();
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let colors = (Color32::LIGHT_BLUE, Color32::BLACK);
            for (text, room) in [
                ("main", f32::INFINITY),
                ("page", f32::INFINITY),
                ("release/2026-12", 60.0),
            ] {
                rects.push(tag(ui, 20.0, 40.0, text, colors, room));
            }
        });
        output.textures_delta.clear();
        let pills: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Rect(rect) => Some((rect.rect, rect.corner_radius)),
                _ => None,
            })
            .collect();
        let words: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Text(text) => Some((text.pos, text.galley.size(), text.galley.elided)),
                _ => None,
            })
            .collect();
        assert_eq!((pills.len(), words.len()), (3, 3));
        for ((pill, radius), (pos, size, _)) in pills.iter().zip(&words) {
            assert_eq!(*radius, CornerRadius::same(PILL));
            assert!((pill.height() - PILL_HEIGHT).abs() < 0.01);
            assert!((pill.center().y - 40.0).abs() <= 0.5, "{pill:?}");
            assert!(pos.x >= pill.left() + UNIT && pos.x + size.x <= pill.right() - UNIT);
            assert!(((pos.y + size.y / 2.0) - pill.center().y).abs() <= 0.5);
        }
        assert!(
            (words[0].0.y - words[1].0.y).abs() < f32::EPSILON,
            "one baseline"
        );
        assert!(
            words[2].2 && rects[2].width() <= 60.0 + 0.5,
            "{:?}",
            rects[2]
        );
    }
}
