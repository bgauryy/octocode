//! Status controls: how a piece of work went and what can be done next. A status pill
//! ("✓ Completed"), a banner ("Request interrupted · Retry"), the morphing pill of an action
//! that lands ("Apply" → "Applied ✓"), a disclosure row (a tool call's header), a segmented
//! choice and a line of telemetry.
//!
//! Each takes its tone as a color (the theme's `added`, `removed`, `modified`, `ai` or the
//! accent), washes it into the panel for the fill and lifts it to the text floor for the ink,
//! so a green word on a pale green pill reads on every theme.

use egui::{
    Align, Color32, CornerRadius, Frame, Id, Layout, Margin, Pos2, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2, epaint::Shadow,
};

use super::{
    HAIRLINE, ICON, ICON_BUTTON, PAD, RADIUS, RADIUS_CARD, ROW, SMALL, TEXT, UNIT, hover_fill,
    label_galley, motion,
};
use crate::theme::{ink_on, mix, readable_on, tint};

/// The height of a status pill and of the morphing action pill.
const PILL_TALL: f32 = ICON_BUTTON;
/// The share of a tone in a status pill's fill and in a banner's fill and border.
const PILL_WASH: f32 = 0.16;
const BANNER_WASH: f32 = 0.10;
const BANNER_EDGE: f32 = 0.38;
/// The room at each side of a pill's words.
const PILL_PAD: f32 = 2.0 * UNIT;
/// The height of a disclosure row: a list row with a little more air.
const DISCLOSURE: f32 = ROW + UNIT;

/// The fill and the ink of a status in `tone` on this panel.
pub fn status_colors(ui: &Ui, tone: Color32) -> (Color32, Color32) {
    let fill = mix(ui.visuals().panel_fill, tone, PILL_WASH);
    (fill, ink_on(tone, ui.visuals().text_color(), fill))
}

/// A status in a round pill: an optional glyph and a word, in `tone` on its wash.
pub fn status_pill(ui: &mut Ui, glyph: &str, text: &str, tone: Color32) -> Response {
    let (fill, ink) = status_colors(ui, tone);
    let mark = (!glyph.is_empty()).then(|| label_galley(ui, glyph, SMALL + 1.0, ink, ICON));
    let word = label_galley(ui, text, SMALL, ink, f32::INFINITY);
    let mark_w = mark.as_ref().map_or(0.0, |mark| mark.size().x + UNIT);
    let size = Vec2::new(2.0 * PILL_PAD + mark_w + word.size().x, PILL_TALL);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(pill_radius());
        ui.painter().rect_filled(rect, radius, fill);
        let mut left = rect.left() + PILL_PAD;
        if let Some(mark) = mark {
            let y = rect.center().y - mark.size().y / 2.0;
            let width = mark.size().x;
            ui.painter().galley(Pos2::new(left, y), mark, ink);
            left += width + UNIT;
        }
        let y = rect.center().y - word.size().y / 2.0;
        ui.painter().galley(Pos2::new(left, y), word, ink);
    }
    response.on_hover_text(text)
}

/// The width a [`status_pill`] of `glyph` and `text` takes, so a row can keep its room.
pub fn status_pill_width(ui: &Ui, glyph: &str, text: &str) -> f32 {
    let ink = ui.visuals().text_color();
    let mark_w = if glyph.is_empty() {
        0.0
    } else {
        label_galley(ui, glyph, SMALL + 1.0, ink, ICON).size().x + UNIT
    };
    2.0 * PILL_PAD + mark_w + label_galley(ui, text, SMALL, ink, f32::INFINITY).size().x
}

/// The corner radius of a pill [`PILL_TALL`] high: half its height.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "half of a 20-point pill fits a u8"
)]
const fn pill_radius() -> u8 {
    (PILL_TALL / 2.0) as u8
}

/// A banner across the conversation: a glyph, a title and a detail line in `tone`'s wash,
/// with an optional action under them. Returns the action's response when there is one.
pub fn banner(
    ui: &mut Ui,
    (glyph, tone): (&str, Color32),
    title: &str,
    detail: &str,
    action: Option<&str>,
) -> Option<Response> {
    let panel = ui.visuals().panel_fill;
    let fill = mix(panel, tone, BANNER_WASH);
    let ink = ink_on(tone, ui.visuals().text_color(), fill);
    let weak = ink_on(
        ui.visuals().weak_text_color(),
        ui.visuals().text_color(),
        fill,
    );
    let mut clicked = None;
    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(HAIRLINE, mix(panel, tone, BANNER_EDGE)))
        .corner_radius(RADIUS_CARD)
        .inner_margin(Margin::same(PAD))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0 * UNIT;
                ui.label(RichText::new(glyph).size(ICON).color(ink));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = UNIT / 2.0;
                    ui.label(RichText::new(title).size(TEXT).strong().color(ink));
                    if !detail.is_empty() {
                        ui.add(egui::Label::new(RichText::new(detail).small().color(weak)).wrap());
                    }
                    if let Some(action) = action {
                        clicked = Some(tone_link(ui, action, ink));
                    }
                });
            });
        });
    clicked
}

/// A word that acts, in `ink`, underlined under the pointer: a banner's "Retry".
fn tone_link(ui: &mut Ui, text: &str, ink: Color32) -> Response {
    let galley = label_galley(ui, text, SMALL, ink, f32::INFINITY);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
    let y = rect.bottom();
    let pos = rect.min;
    ui.painter().galley(pos, galley, ink);
    if response.hovered() {
        ui.painter()
            .hline(rect.x_range(), y, Stroke::new(HAIRLINE, ink));
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, text));
    super::focus_ring(ui, &response);
    response
}

/// An action that lands and says so: a primary pill reading `idle` that, once `done`, turns
/// to the success tone reading `landed` and a check, over [`motion::SNAP`]. `colors` are the
/// accent and the success tone. Clicks count only while not `done`. `id` keeps the morph's
/// progress across frames.
pub fn morph_pill(
    ui: &mut Ui,
    id: Id,
    done: bool,
    (idle, landed): (&str, &str),
    (accent, success): (Color32, Color32),
) -> Response {
    let t = motion::ease(ui, id, done, motion::SNAP);
    let fill = mix(accent, success, t);
    let ink = readable_on(fill);
    let landed = format!("{landed} {}", crate::icons::CHECK);
    let before = label_galley(ui, idle, SMALL, ink, f32::INFINITY);
    let after = label_galley(ui, &landed, SMALL, ink, f32::INFINITY);
    let width = 2.0 * PILL_PAD + egui::lerp(before.size().x..=after.size().x, t);
    let sense = if done { Sense::hover() } else { Sense::click() };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, PILL_TALL), sense);
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(RADIUS);
        let hovered = response.hovered() && !done && ui.is_enabled();
        let fill = if hovered { mix(fill, ink, 0.1) } else { fill };
        elevate(ui, rect, radius, if hovered { 1.0 } else { 0.0 });
        ui.painter().rect_filled(rect, radius, fill);
        for (galley, alpha) in [(before, 1.0 - t), (after, t)] {
            if alpha > 0.01 {
                let pos = rect.center() - galley.size() / 2.0;
                ui.painter().galley_with_override_text_color(
                    pos,
                    galley,
                    ink.gamma_multiply(alpha),
                );
            }
        }
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled() && !done, idle)
    });
    super::focus_ring(ui, &response);
    response
}

/// The soft shadow under a control raised by `lift` (`0` at rest, `1` under the pointer):
/// the button hover elevation.
pub fn elevate(ui: &Ui, rect: Rect, radius: CornerRadius, lift: f32) {
    if lift <= 0.0 {
        return;
    }
    let base = if ui.visuals().dark_mode {
        Color32::BLACK
    } else {
        ui.visuals().text_color()
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "lift is in 0..=1, so the alpha stays in 0..=60"
    )]
    let alpha = (60.0 * lift.clamp(0.0, 1.0)) as u8;
    let shadow = Shadow {
        offset: [0, 2],
        blur: 8,
        spread: 0,
        color: tint(base, alpha),
    };
    ui.painter().add(shadow.as_shape(rect, radius));
}

/// The header of something that folds (a tool call, a reasoning block): a glyph, a title, a
/// quieter detail, and a chevron at the right, down while `open`. Click to fold.
pub fn disclosure_row(
    ui: &mut Ui,
    glyph: &str,
    (title, detail): (&str, &str),
    open: bool,
) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), DISCLOSURE), Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        let (ink, weak) = (visuals.text_color(), visuals.weak_text_color());
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(RADIUS), hover_fill(ui));
        }
        let mut left = rect.left() + UNIT * 1.5;
        if !glyph.is_empty() {
            let mark = label_galley(ui, glyph, ICON, weak, ICON * 2.0);
            let y = rect.center().y - mark.size().y / 2.0;
            let w = mark.size().x;
            ui.painter().galley(Pos2::new(left, y), mark, weak);
            left += w + 2.0 * UNIT;
        }
        let room = (rect.right() - ICON - 2.0 * UNIT - left).max(0.0);
        let head = label_galley(ui, title, TEXT, ink, room);
        let used = head.size().x;
        ui.painter().galley(
            Pos2::new(left, rect.center().y - head.size().y / 2.0),
            head,
            ink,
        );
        if !detail.is_empty() && room - used > 3.0 * UNIT {
            let quiet = label_galley(ui, detail, SMALL, weak, room - used - 2.0 * UNIT);
            let pos = Pos2::new(
                left + used + 2.0 * UNIT,
                rect.center().y - quiet.size().y / 2.0,
            );
            ui.painter().galley(pos, quiet, weak);
        }
        let chevron = Pos2::new(rect.right() - UNIT - ICON / 2.0, rect.center().y);
        super::chevron(ui, chevron, open, weak);
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, title));
    super::focus_ring(ui, &response);
    response
}

/// A few choices on one track, the chosen one raised: a segmented control. Returns the
/// choice clicked this frame. A disabled `Ui` draws every segment dimmed and takes no clicks.
pub fn segmented(ui: &mut Ui, choices: &[&str], chosen: usize) -> Option<usize> {
    let visuals = ui.visuals().clone();
    let galleys: Vec<_> = choices
        .iter()
        .map(|text| label_galley(ui, text, SMALL, visuals.text_color(), f32::INFINITY))
        .collect();
    let widths: Vec<f32> = galleys
        .iter()
        .map(|galley| galley.size().x + 4.0 * UNIT)
        .collect();
    let width = widths.iter().sum::<f32>() + UNIT;
    let (track, held) =
        ui.allocate_exact_size(Vec2::new(width, ICON_BUTTON + UNIT), Sense::hover());
    let radius = CornerRadius::same(RADIUS);
    ui.painter().rect_filled(
        track,
        radius,
        mix(visuals.panel_fill, visuals.text_color(), 0.06),
    );
    let mut picked = None;
    let mut left = track.left() + UNIT / 2.0;
    let base = held.id;
    for (at, (galley, segment)) in galleys.into_iter().zip(widths).enumerate() {
        let rect = Rect::from_min_size(
            Pos2::new(left, track.top() + UNIT / 2.0),
            Vec2::new(segment, ICON_BUTTON),
        );
        left += segment;
        let response = ui.interact(rect, base.with(("segment", at)), Sense::click());
        let on = at == chosen;
        if on {
            elevate(ui, rect, radius, 0.6);
            ui.painter()
                .rect_filled(rect, radius, visuals.extreme_bg_color);
            ui.painter()
                .rect_stroke(rect, radius, super::soft_line(ui), StrokeKind::Inside);
        } else if response.hovered() && ui.is_enabled() {
            ui.painter().rect_filled(rect, radius, hover_fill(ui));
        }
        let ink = if on && ui.is_enabled() {
            visuals.text_color()
        } else {
            visuals.weak_text_color()
        };
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter()
            .galley_with_override_text_color(pos, galley, ink);
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, choices[at])
        });
        super::focus_ring(ui, &response);
        if response.clicked() {
            picked = Some(at);
        }
    }
    picked
}

/// A line of telemetry: each value in the text color with its label after it in the weak
/// color, parted by middle dots (`1,240 tokens · 4 in · 812 out · 1/42 cache`).
pub fn meta_line(ui: &mut Ui, parts: &[(&str, &str)]) -> Response {
    let visuals = ui.visuals();
    let (ink, weak) = (
        visuals.weak_text_color(),
        mix(visuals.weak_text_color(), visuals.panel_fill, 0.25),
    );
    let font = egui::FontId::proportional(SMALL);
    let mut job = egui::text::LayoutJob::default();
    for (at, (value, label)) in parts.iter().enumerate() {
        if at > 0 {
            job.append(" · ", 0.0, egui::TextFormat::simple(font.clone(), weak));
        }
        job.append(value, 0.0, egui::TextFormat::simple(font.clone(), ink));
        if !label.is_empty() {
            job.append(label, UNIT, egui::TextFormat::simple(font.clone(), weak));
        }
    }
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.add(egui::Label::new(job).truncate())
    })
    .inner
}
