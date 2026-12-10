//! Line numbers and debugger margin for viewport-windowed source.
use crate::editor::highlight::CodeColors;
use eframe::egui::{self, FontId, Ui};
use tiny_ui::design;
#[expect(
    clippy::cast_precision_loss,
    reason = "line counts up to 16M fit smoothly in f32 pixel coordinates"
)]
pub(super) fn paint_window_gutter(
    ui: &mut Ui,
    win_start: usize,
    win_line_count: usize,
    geometry: super::Geometry,
    font: &FontId,
    colors: &CodeColors,
    marks: &mut super::super::debug_marks::DebugMarks,
) {
    let super::Geometry { gutter, row } = geometry;
    let (gutter_rect, _) = ui.allocate_exact_size(
        egui::vec2(gutter, (win_line_count as f32) * row),
        egui::Sense::hover(),
    );
    for offset in 0..win_line_count {
        let line_no = win_start + offset + 1;
        let y = gutter_rect.top() + (offset as f32 + 0.5) * row;
        if let Ok(line) = u32::try_from(line_no) {
            let rect = egui::Rect::from_center_size(
                egui::pos2(gutter_rect.left() + design::ICON_BUTTON / 2.0, y),
                egui::vec2(design::ICON_BUTTON, row),
            );
            marks.row(ui, rect, line);
            if marks.paused == Some(line) {
                ui.painter().rect_filled(
                    egui::Rect::from_min_max(
                        egui::pos2(gutter_rect.right(), rect.top()),
                        egui::pos2(ui.clip_rect().right(), rect.bottom()),
                    ),
                    0,
                    design::debug_controls::execution_fill(),
                );
            }
        }
        ui.painter().text(
            egui::pos2(gutter_rect.right() - 8.0, y),
            egui::Align2::RIGHT_CENTER,
            line_no.to_string(),
            font.clone(),
            colors.plain.gamma_multiply(0.55),
        );
    }
}
