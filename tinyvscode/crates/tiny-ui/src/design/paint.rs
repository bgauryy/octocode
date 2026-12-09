//! Painting helpers every view shares: list rows and their text, fills and lines.

use std::sync::Arc;

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Color32, CornerRadius, FontId, Frame, Galley, Margin, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, TextFormat, TextStyle, Ui, Vec2,
};

use super::{PAD, ROW, UNIT};

/// The text of a list row: parts in different colors on one line, with a gap between them
/// (a name and its dimmer detail, a line number and its text). Empty parts are left out.
pub fn row_text(ui: &Ui, parts: &[(&str, Color32)]) -> LayoutJob {
    let font = TextStyle::Body.resolve(ui.style());
    let mut text = LayoutJob::default();
    for (part, color) in parts.iter().filter(|(part, _)| !part.is_empty()) {
        let gap = if text.is_empty() { 0.0 } else { 2.0 * UNIT };
        text.append(part, gap, TextFormat::simple(font.clone(), *color));
    }
    text
}

/// Lays out `job` on one line no wider than `width`, ending in an ellipsis when it is cut.
pub fn one_line(ui: &Ui, mut job: LayoutJob, width: f32) -> Arc<Galley> {
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    ui.painter().layout_job(job)
}

/// `text` in one color and size, on one line no wider than `width`.
pub fn label_galley(ui: &Ui, text: &str, size: f32, color: Color32, width: f32) -> Arc<Galley> {
    let job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat::simple(FontId::proportional(size), color),
    );
    one_line(ui, job, width)
}

/// Paints a galley with its left edge at `left`, centered vertically in `rect`.
pub fn paint_left(ui: &Ui, rect: Rect, left: f32, galley: Arc<Galley>) {
    let pos = Pos2::new(left, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(pos, galley, ui.visuals().text_color());
}

/// The fill under the pointer: a row, a tab, an icon button.
pub fn hover_fill(ui: &Ui) -> Color32 {
    ui.visuals().widgets.hovered.weak_bg_fill
}

/// The fill of the selected row.
pub fn selected_fill(ui: &Ui) -> Color32 {
    ui.visuals().selection.bg_fill
}

/// The color of separators and borders.
pub fn line_color(ui: &Ui) -> Color32 {
    ui.visuals().widgets.noninteractive.bg_stroke.color
}

/// A list row: the whole available width, [`ROW`] high, with the hover fill under the
/// pointer and the selected fill when `selected`. The caller paints the content in the
/// returned rectangle.
pub fn list_row(ui: &mut Ui, selected: bool) -> (Rect, Response) {
    list_row_sense(ui, selected, Sense::click())
}

/// Like [`list_row`], also sensing pointer drags for Explorer and reorderable rows.
pub fn list_row_draggable(ui: &mut Ui, selected: bool) -> (Rect, Response) {
    list_row_sense(ui, selected, Sense::click_and_drag())
}

fn list_row_sense(ui: &mut Ui, selected: bool, sense: Sense) -> (Rect, Response) {
    let size = Vec2::new(ui.available_width(), ROW);
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let fill = if selected {
        Some(selected_fill(ui))
    } else if response.hovered() {
        Some(hover_fill(ui))
    } else {
        None
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, 0.0, fill);
    }
    focus_ring(ui, &response);
    (rect, response)
}

/// The keyboard focus of a clickable control: a 1-point ring in the selection color, so Tab
/// shows where it is.
pub fn focus_ring(ui: &Ui, response: &Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.shrink(0.5),
            CornerRadius::same(super::RADIUS),
            super::focus_stroke(ui),
            StrokeKind::Inside,
        );
    }
}

/// Draws `add` with the panel padding at its left and right: boxes, buttons and text in a
/// side bar, while list rows run the full width.
pub fn padded<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::NONE
        .inner_margin(Margin::symmetric(PAD, 0))
        .show(ui, add)
        .inner
}

/// Lays out a list without gaps between rows, so hover fills meet.
pub fn tight<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui)
    })
    .inner
}

/// The keyboard cursor of a list: a 1-point outline in the selection color around the rows
/// between `ys`, across the list's width.
pub fn focus_outline(ui: &Ui, ys: std::ops::RangeInclusive<f32>) {
    let rect = Rect::from_x_y_ranges(ui.max_rect().x_range(), ys).shrink(0.5);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(super::RADIUS),
        super::focus_stroke(ui),
        StrokeKind::Inside,
    );
}

/// Paints `galley` with its ink (not its line box) centered on `center`, on whole pixels: a
/// digit in a count pill or badge then sits in the middle, where a line box leaves it low.
pub fn paint_centered(ui: &Ui, center: Pos2, galley: Arc<Galley>, color: Color32) {
    let ink = galley.mesh_bounds;
    let pos = center - ink.center().to_vec2();
    let scale = ui.ctx().pixels_per_point();
    let snapped = Pos2::new(
        (pos.x * scale).round() / scale,
        (pos.y * scale).round() / scale,
    );
    ui.painter().galley(snapped, galley, color);
}

/// The color of a divider inside one surface (between a form's navigation and its fields,
/// the two halves of the command center): half as strong as [`line_color`], which stays for
/// the edges between regions, so inner structure recedes.
pub fn soft_line_color(ui: &Ui) -> Color32 {
    crate::theme::mix(line_color(ui), ui.visuals().panel_fill, 0.5)
}

/// A disclosure chevron centered on `center`: down when `open`, right otherwise. The same
/// codicon the trees use, so every fold in the window opens with one mark.
pub fn chevron(ui: &Ui, center: Pos2, open: bool, ink: Color32) {
    let glyph = if open {
        crate::icons::EXPANDED
    } else {
        crate::icons::COLLAPSED
    };
    let galley = label_galley(ui, glyph, super::ICON, ink, f32::INFINITY);
    paint_centered(ui, center, galley, ink);
}

/// Conversation bubble used for the chat launcher and the empty conversation.
pub fn chat_mark(ui: &Ui, center: Pos2, width: f32, ink: Color32) {
    let box_rect = Rect::from_center_size(
        center - egui::vec2(0.0, 1.0),
        egui::vec2(width, width * 0.7),
    );
    let stroke = Stroke::new(super::GLYPH_STROKE, ink);
    ui.painter()
        .rect_stroke(box_rect, super::RADIUS, stroke, StrokeKind::Inside);
    let tail = box_rect.left_bottom() + egui::vec2(width * 0.24, -1.0);
    ui.painter()
        .line_segment([tail, tail + egui::vec2(0.0, 3.0)], stroke);
    ui.painter().line_segment(
        [tail + egui::vec2(0.0, 3.0), tail + egui::vec2(4.0, 0.0)],
        stroke,
    );
    for offset in [-0.2, 0.0, 0.2] {
        ui.painter().circle_filled(
            box_rect.center() + egui::vec2(width * offset, 0.0),
            0.9,
            ink,
        );
    }
}
