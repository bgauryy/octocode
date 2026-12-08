//! The find bar's match highlights over the editor's text.

use eframe::egui::text::CCursor;
use eframe::egui::{self, Color32, Galley, Pos2, Ui};

use super::BufferFindState;

impl BufferFindState {
    pub fn paint_highlights(&self, ui: &Ui, galley: &Galley, origin: Pos2, accent: Color32) {
        if !self.open || self.matches.is_empty() {
            return;
        }
        let painter = ui.painter();
        let passive = accent.gamma_multiply(0.24);
        let active_fill = accent.gamma_multiply(0.50);
        // Only the matches in view are measured: the visible characters, found in the galley,
        // bound a binary search over the matches (in text order).
        let clip = ui.clip_rect();
        let first_char = usize::from(galley.cursor_from_pos(clip.min - origin).index);
        let last_char = usize::from(galley.cursor_from_pos(clip.max - origin).index);
        let from = self.matches.partition_point(|m| m.3 < first_char);
        let shown = self.matches[from..]
            .iter()
            .take_while(|m| m.2 <= last_char)
            .enumerate()
            .map(|(i, m)| (from + i, m));
        for (idx, &(_, _, c_start, c_end)) in shown {
            let p1 = galley.pos_from_cursor(CCursor::new(c_start));
            let p2 = galley.pos_from_cursor(CCursor::new(c_end));
            if (p1.min.y - p2.min.y).abs() < 1.0 {
                let rect =
                    egui::Rect::from_min_max(origin + p1.min.to_vec2(), origin + p2.max.to_vec2());
                if ui.clip_rect().intersects(rect) {
                    painter.rect_filled(
                        rect,
                        2.0,
                        if idx == self.active {
                            active_fill
                        } else {
                            passive
                        },
                    );
                }
            }
        }
    }
}
