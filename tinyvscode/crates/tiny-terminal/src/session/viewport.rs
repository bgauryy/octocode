//! Scrolling, prompt navigation, selection, and screen clear operations on [`Terminal`].

use std::sync::atomic::Ordering;

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};

use super::{Terminal, grid_i32, line_i32, visible_point};

impl Terminal {
    /// Scrolls the view through the scrollback; positive is toward older output.
    pub fn scroll(&self, lines: i32) {
        self.term.lock().scroll_display(Scroll::Delta(lines));
        self.selection_epoch.fetch_add(1, Ordering::Relaxed);
    }

    pub fn scroll_to_bottom(&self) {
        self.term.lock().scroll_display(Scroll::Bottom);
        self.selection_epoch.fetch_add(1, Ordering::Relaxed);
    }

    /// Scrolls the viewport so `abs_line` sits comfortably inside the visible screen.
    pub fn scroll_to_abs_line(&self, abs_line: i32) {
        let mut term = self.term.lock();
        let grid = term.grid();
        let hist = grid_i32(grid.history_size());
        let current = grid_i32(grid.display_offset());
        let anchor = i32::from(self.size.lines) / 3;
        let target = (anchor - abs_line).clamp(0, hist);
        if target != current {
            term.scroll_display(Scroll::Delta(target - current));
            self.selection_epoch.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Jumps to the previous (`prev = true`) or next (`prev = false`) `OSC 133` prompt mark,
    /// falling back to a half-page scroll when the shell has not emitted prompt marks.
    pub fn jump_prompt(&self, prev: bool) {
        let (current_offset, hist) = {
            let term = self.term.lock();
            (
                grid_i32(term.grid().display_offset()),
                grid_i32(term.grid().history_size()),
            )
        };
        let marks: Vec<i64> = self
            .images
            .lock()
            .map(|s| s.prompts().iter().map(|m| m.abs_line).collect())
            .unwrap_or_default();
        if marks.is_empty() {
            let half = (i32::from(self.size.lines) / 2).max(1);
            self.scroll(if prev { half } else { -half });
            return;
        }
        let top_abs = i64::from(1 - current_offset);
        let chosen = if prev {
            marks.iter().rev().copied().find(|&l| l < top_abs)
        } else {
            marks.iter().copied().find(|&l| l > top_abs)
        };
        match chosen {
            Some(line) => {
                let target = (1i32.saturating_sub(line_i32(line))).clamp(0, hist);
                let mut term = self.term.lock();
                let cur = grid_i32(term.grid().display_offset());
                if target != cur {
                    term.scroll_display(Scroll::Delta(target - cur));
                    self.selection_epoch.fetch_add(1, Ordering::Relaxed);
                }
            }
            None if !prev => self.scroll_to_bottom(),
            None => {}
        }
    }

    /// Starts a selection at a visible cell.
    pub fn select_start(&self, line: u16, column: u16, kind: SelectionType) {
        let mut term = self.term.lock();
        let point = visible_point(&term, line, column);
        term.selection = Some(Selection::new(kind, point, Side::Left));
        self.selection_epoch.fetch_add(1, Ordering::Relaxed);
    }

    /// Extends the selection to a visible cell.
    pub fn select_to(&self, line: u16, column: u16) {
        let mut term = self.term.lock();
        let point = visible_point(&term, line, column);
        if let Some(selection) = term.selection.as_mut() {
            selection.update(point, Side::Right);
            self.selection_epoch.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn clear_selection(&self) {
        self.term.lock().selection = None;
        self.selection_epoch.fetch_add(1, Ordering::Relaxed);
    }

    /// Selects every line, the scrollback included.
    pub fn select_all(&self) {
        let mut term = self.term.lock();
        let (top, bottom) = (term.topmost_line(), term.bottommost_line());
        let last = term.last_column();
        let mut selection = Selection::new(
            SelectionType::Simple,
            Point::new(top, Column(0)),
            Side::Left,
        );
        selection.update(Point::new(bottom, last), Side::Right);
        term.selection = Some(selection);
        self.selection_epoch.fetch_add(1, Ordering::Relaxed);
    }

    /// Empties the scrollback, clears inline images and prompt marks, and asks the program to redraw (Ctrl+L).
    pub fn clear(&self) {
        {
            let mut term = self.term.lock();
            term.selection = None;
            term.grid_mut().clear_history();
        }
        if let Ok(mut imgs) = self.images.lock() {
            imgs.delete(None);
            imgs.clear_prompts();
        }
        self.layout_epoch.fetch_add(1, Ordering::Relaxed);
        self.write(&b"\x0c"[..]);
    }

    pub fn selection_text(&self) -> Option<String> {
        self.term
            .lock()
            .selection_to_string()
            .filter(|text| !text.is_empty())
    }
}
