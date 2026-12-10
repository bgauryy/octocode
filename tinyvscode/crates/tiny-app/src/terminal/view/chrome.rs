//! The pane's chrome over the grid: the scrollback thumb and the jump-to-bottom pill.

use eframe::egui::{self, Align2, CornerRadius, FontId, Painter, Rect, Response, Sense, Ui};

use super::TermView;
use crate::terminal::session::{Snapshot, Terminal};
use tiny_ui::design;

impl TermView {
    /// 6. Floating "↓ Bottom" / "↓ New output" pill when scrolled up in history.
    pub(super) fn paint_bottom_pill(
        &mut self,
        ui: &Ui,
        outer_painter: &Painter,
        pill_rect: Rect,
        terminal: &mut Terminal,
        response: &Response,
    ) {
        let unread = terminal.has_unread_output();
        let pill_resp = ui.interact(pill_rect, response.id.with("jump-bottom"), Sense::click());
        let accent = ui.visuals().hyperlink_color;
        let fill = if unread {
            accent
        } else if pill_resp.hovered() {
            ui.visuals().widgets.hovered.bg_fill
        } else {
            ui.visuals().panel_fill
        };
        let fg_col = if unread {
            tiny_ui::theme::readable_on(accent)
        } else {
            ui.visuals().text_color()
        };
        outer_painter.rect_filled(pill_rect, CornerRadius::same(design::PILL), fill);
        outer_painter.rect_stroke(
            pill_rect,
            CornerRadius::same(design::PILL),
            design::line(ui),
            egui::StrokeKind::Inside,
        );
        let label = if unread {
            "↓ New output"
        } else {
            "↓ Bottom"
        };
        outer_painter.text(
            pill_rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(design::SMALL),
            fg_col,
        );
        if pill_resp
            .on_hover_text("Scroll to bottom of terminal output")
            .clicked()
        {
            self.scroll_rest = 0.0;
            terminal.scroll_to_bottom();
            terminal.mark_output_seen();
            response.request_focus();
        }
    }
}

impl TermView {
    /// Use the same scroll-area scrollbar as lists and editors, without laying out history.
    /// The empty virtual extent maps top-origin UI offsets to bottom-origin terminal history.
    pub(super) fn scroll_bar(
        &mut self,
        ui: &mut Ui,
        outer: Rect,
        terminal: &Terminal,
        snapshot: &Snapshot,
        cell_height: f32,
    ) -> bool {
        if snapshot.history_size == 0
            || terminal
                .mode()
                .contains(crate::terminal::TermMode::ALT_SCREEN)
        {
            return false;
        }
        let track = Rect::from_min_max(
            egui::pos2(outer.right() - super::RIGHT_GUTTER, outer.top()),
            outer.max,
        );
        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("terminal-scrollbar")
                .max_rect(track),
        );
        let history = design::points(snapshot.history_size);
        let current = design::points(snapshot.display_offset) + self.scroll_rest;
        let output = tiny_ui::scroll::vertical()
            .id_salt("history")
            .min_scrolled_width(0.0)
            .min_scrolled_height(0.0)
            .max_height(track.height())
            .auto_shrink(false)
            .vertical_scroll_offset((history - current).max(0.0) * cell_height)
            .show(&mut bar, |ui| {
                ui.set_min_height(track.height() + history * cell_height);
            });
        let target = (history - output.state.clamped_offset().y / cell_height).clamp(0.0, history);
        if (target - current).abs() > f32::EPSILON {
            terminal.scroll(
                super::sat_i32(target.floor())
                    - super::sat_i32(design::points(snapshot.display_offset)),
            );
            self.scroll_rest = target.fract();
            ui.ctx().request_repaint();
        }
        ui.rect_contains_pointer(track)
    }
}
