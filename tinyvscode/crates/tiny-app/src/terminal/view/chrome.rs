//! The pane's chrome over the grid: the scrollback thumb and the jump-to-bottom pill.

use eframe::egui::{
    self, Align2, CornerRadius, FontId, Painter, Pos2, Rect, Response, Sense, Ui, Vec2,
};

use super::TermView;
use super::show::Frame;
use crate::terminal::session::{Snapshot, Terminal};
use tiny_ui::design;

const MIN_SCROLL_THUMB: f32 = 18.0;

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

/// 5. Proportional scrollback thumb along the right edge.
pub(super) fn paint_scroll_thumb(
    outer_painter: &Painter,
    snapshot: &Snapshot,
    terminal: &Terminal,
    frame: &Frame,
) {
    if snapshot.history_size == 0 {
        return;
    }
    let outer = frame.outer;
    let total = design::points((snapshot.history_size + usize::from(terminal.size().lines)).max(1));
    let track_top = outer.top() + 3.0;
    let track_h = (outer.height() - 6.0).max(12.0);
    let thumb_h = scroll_thumb_height(terminal.size().lines, total, track_h);
    let sub_lines = if frame.cell.y > 0.0 {
        frame.sub_line_px / frame.cell.y
    } else {
        0.0
    };
    let frac = 1.0
        - ((design::points(snapshot.display_offset) + sub_lines)
            / design::points(snapshot.history_size))
        .clamp(0.0, 1.0);
    let thumb_y = track_top + (track_h - thumb_h) * frac;
    let thumb_rect = Rect::from_min_size(
        Pos2::new(outer.right() - 6.0, thumb_y),
        Vec2::new(3.5, thumb_h),
    );
    let alpha = if snapshot.display_offset > 0 {
        0.42
    } else {
        0.22
    };
    outer_painter.rect_filled(
        thumb_rect,
        CornerRadius::same(2),
        frame.palette.foreground.gamma_multiply(alpha),
    );
}

fn scroll_thumb_height(visible_lines: u16, total_lines: f32, track_height: f32) -> f32 {
    let proportional = (f32::from(visible_lines) / total_lines) * track_height;
    proportional.clamp(MIN_SCROLL_THUMB.min(track_height), track_height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_thumb_fits_the_track_while_the_terminal_collapses() {
        let short_track = MIN_SCROLL_THUMB * 0.75;
        assert!((scroll_thumb_height(1, 100.0, short_track) - short_track).abs() < f32::EPSILON);
        let regular_track = MIN_SCROLL_THUMB * 4.0;
        assert!(
            (scroll_thumb_height(1, 100.0, regular_track) - MIN_SCROLL_THUMB).abs() < f32::EPSILON
        );
    }
}
