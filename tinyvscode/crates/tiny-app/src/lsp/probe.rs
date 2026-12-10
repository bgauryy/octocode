//! Scripted observation of rendered LSP popup geometry.
use super::{Drawn, State};
#[cfg(test)]
use eframe::egui::Rect;
use eframe::egui::{self, Context};

impl State {
    /// Tells a scripted run that the server's answer is on show, a few frames after it
    /// first was: a pop-up takes its size from the frames before, and fades in.
    pub(super) fn mark_shown(&mut self, ctx: &Context, shown: bool) {
        if self.probe == 0 {
            return;
        }
        let frame = ctx.cumulative_frame_nr();
        if !shown {
            self.probe_shown_at = None;
            return;
        }
        let since = *self.probe_shown_at.get_or_insert(frame);
        // Pop-ups also fade in over their first frames.
        if frame >= since + 8 {
            crate::shell::smoke::lsp_shown(ctx);
        }
    }

    #[expect(
        clippy::print_stderr,
        reason = "TINYEDITOR_TIMING logs popup bounds, active-line bounds, focused widget and caret"
    )]
    pub(super) fn log_probe_geometry(&self, ctx: &Context, drawn: &Drawn<'_>) {
        if self.probe == 0 || self.rects.is_empty() {
            return;
        }
        let Some(since) = self.probe_shown_at else {
            return;
        };
        if ctx.cumulative_frame_nr() == since + 8 && std::env::var_os("TINYEDITOR_TIMING").is_some()
        {
            let focused = ctx.memory(egui::Memory::focused);
            eprintln!(
                "tinyeditor: popup geometry active_line={:?} popups={:?} focused_matches_editor={} focused={focused:?} caret={:?}",
                self.active_line,
                self.rects,
                focused == Some(drawn.widget),
                drawn.caret,
            );
        }
    }
    /// Screen rectangles of all popups drawn on the most recent frame, bottom-to-top.
    #[cfg(test)]
    pub fn popup_rects(&self) -> &[Rect] {
        &self.rects
    }

    /// Screen rectangle of the active caret line on the most recent frame.
    #[cfg(test)]
    pub fn active_line_rect(&self) -> Option<Rect> {
        self.active_line
    }
}
