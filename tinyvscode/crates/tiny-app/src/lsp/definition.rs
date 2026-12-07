//! Cmd over a word: it is underlined as a link, its definition is previewed (through the
//! hover box), and a click goes there.

use std::ops::Range;

use eframe::egui::text::CCursor;
use eframe::egui::{CursorIcon, Stroke, Ui};

use super::{Ask, Drawn, State};
use crate::look::design;

/// Underlines `word` in the link color: Cmd+click goes to its definition.
pub(crate) fn paint_link(ui: &Ui, drawn: &Drawn<'_>, word: &Range<usize>) {
    let left = drawn.galley.pos_from_cursor(CCursor::new(word.start));
    let right = drawn.galley.pos_from_cursor(CCursor::new(word.end));
    let y = drawn.origin.y + left.max.y - design::MARK / 2.0;
    ui.painter().hline(
        drawn.origin.x + left.min.x..=drawn.origin.x + right.min.x,
        y,
        Stroke::new(1.0, ui.visuals().hyperlink_color),
    );
}

impl State {
    /// The word under the pointer while Cmd is held: a link, which a click follows. Returns
    /// whether it was clicked.
    pub(crate) fn follow_link(
        &mut self,
        ui: &Ui,
        drawn: &Drawn<'_>,
        at: usize,
        word: &Range<usize>,
        clicked: bool,
    ) -> bool {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        paint_link(ui, drawn, word);
        if clicked {
            self.close_hover();
            self.ask(Ask::GoTo { at }, drawn.text);
        }
        clicked
    }
}
