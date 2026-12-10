//! One frame of a terminal pane: size the grid to the pane, take focus and input, keep the
//! Find matches current, then paint.

use std::sync::Arc;

use crate::terminal::TermMode;
use eframe::egui::{self, EventFilter, FontId, Pos2, Rect, Response, Sense, Ui, Vec2};

use super::{
    LEFT_GUTTER, RIGHT_GUTTER, SnapshotKey, TermView, find_bar_rect, jump_bottom_rect, sat_u16,
};
use crate::terminal::session::{GridSize, Snapshot, Terminal};
use tiny_ui::design;
use tiny_ui::theme::Palette;

/// Where a frame draws: the grid `rect` inside the pane `outer`, the size of one `cell`, the
/// active sub-line scroll shift `sub_line_px`, the font and the palette.
pub(super) struct Frame<'a> {
    pub(super) rect: Rect,
    pub(super) outer: Rect,
    pub(super) cell: Vec2,
    pub(super) sub_line_px: f32,
    pub(super) font: FontId,
    pub(super) palette: &'a Palette,
}

impl TermView {
    /// Fills `ui` with the terminal, in the colors of `palette` and the style's monospace
    /// font. `grab_focus` moves keyboard focus to it; `split_indicator` marks the focused
    /// pane when several split terminals share the viewport. Returns whether this terminal
    /// pane (or its Find bar) holds focus.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        terminal: &mut Terminal,
        grab_focus: bool,
        split_indicator: bool,
        palette: &Palette,
    ) -> bool {
        let font: FontId = egui::TextStyle::Monospace.resolve(ui.style());
        self.sync_atlas_generation(ui.ctx());
        let (cell_w, cell_h) =
            ui.fonts_mut(|fonts| (fonts.glyph_width(&font, 'M'), fonts.row_height(&font)));
        let cell = Vec2::new(cell_w.max(1.0), cell_h.max(1.0));

        // The terminal's background fills the pane; the grid keeps breathing room for prompt
        // dots on the left and the floating scrollbar on the right.
        let outer = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(outer, Sense::click_and_drag());
        let outer_painter = ui.painter_at(outer);
        outer_painter.rect_filled(outer, 0.0, palette.background);
        let rect = grid_rect(outer);
        fit_grid(ui, terminal, rect, cell);

        // Reserve clicks inside overlays (Find bar / Jump-to-bottom pill) before stealing focus.
        let find_rect = self.find_open.then(|| find_bar_rect(outer));
        let ptr_in_find = find_rect
            .zip(ui.input(|i| i.pointer.interact_pos()))
            .is_some_and(|(r, p)| r.contains(p));
        let focused = self.take_focus(ui, terminal, &response, grab_focus, ptr_in_find);

        let mut snapshot = self.cached_or_snapshot(terminal, palette);
        let pointer_in_scrollbar = self.scroll_bar(ui, outer, terminal, &snapshot, cell.y);
        snapshot = self.cached_or_snapshot(terminal, palette);
        if snapshot.display_offset == 0 && self.scroll_rest == 0.0 {
            terminal.mark_output_seen();
        }

        // Compute Jump-to-bottom pill rect when scrolled into history so clicks don't start a selection.
        let bottom_pill = (snapshot.display_offset > 0).then(|| jump_bottom_rect(outer));
        let ptr_in_overlay = ptr_in_find
            || pointer_in_scrollbar
            || bottom_pill
                .zip(ui.input(|i| i.pointer.interact_pos()))
                .is_some_and(|(r, p)| r.contains(p));
        if !ptr_in_overlay {
            self.mouse(ui, terminal, &response, rect, cell, &snapshot);
            snapshot = self.cached_or_snapshot(terminal, palette);
        }
        attach_menu(ui, terminal, &response);

        if self.refresh_find(ui.ctx(), terminal) {
            snapshot = self.cached_or_snapshot(terminal, palette);
        }
        if snapshot.top_overhang_row.is_none() {
            self.scroll_rest = 0.0;
        }
        let search_hits = Arc::clone(&self.find_hits);

        let sub_line_px = if terminal.mode().intersects(TermMode::MOUSE_MODE) {
            0.0
        } else {
            self.sub_line_offset_px(&snapshot, cell.y)
        };
        let frame = Frame {
            rect,
            outer,
            cell,
            sub_line_px,
            font,
            palette,
        };
        self.paint(ui, terminal, &snapshot, &frame, &search_hits, focused);
        if let Some(pill_rect) = bottom_pill {
            self.paint_bottom_pill(ui, &outer_painter, pill_rect, terminal, &response);
        }

        // 7. Focused pane accent hairline when multiple split terminals are shown side by side.
        let mut find_has_focus = false;
        if self.find_open {
            find_has_focus = self.draw_find_bar(ui, outer, terminal, &search_hits, &response);
        }
        let any_focused = focused || find_has_focus;
        if split_indicator && any_focused {
            let bar = Rect::from_min_size(outer.min, Vec2::new(outer.width(), design::MARK));
            outer_painter.rect_filled(bar, 0.0, ui.visuals().hyperlink_color);
        }
        any_focused
    }

    /// Takes keyboard focus when asked or clicked, tells a program that wants them about focus
    /// changes, and handles the keyboard while focused. Returns whether the pane has focus.
    fn take_focus(
        &mut self,
        ui: &Ui,
        terminal: &mut Terminal,
        response: &Response,
        grab_focus: bool,
        ptr_in_find: bool,
    ) -> bool {
        if (grab_focus && !self.find_focus_input)
            || (!ptr_in_find && (response.clicked() || response.drag_started()))
        {
            response.request_focus();
        }
        let focused = response.has_focus();

        // Emit DECSET `?1004` focus transitions (`CSI I` / `CSI O`) for editors like Neovim/Helix/tmux.
        if focused != self.had_focus {
            self.had_focus = focused;
            if terminal.mode().contains(TermMode::FOCUS_IN_OUT) {
                let seq: &'static [u8] = if focused { b"\x1b[I" } else { b"\x1b[O" };
                terminal.write(seq);
            }
            if !focused {
                self.ime_preedit.clear();
            }
        }

        if focused {
            // Tab, arrows and Escape belong to the shell, not to egui's focus navigation.
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    response.id,
                    EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
            self.keyboard_and_ime(ui, terminal);
        }
        focused
    }

    /// Search matches for the floating Find bar, cached across frames by `(query,
    /// content_epoch)` and coalesced during continuous output bursts so live logs do not
    /// rescan all 10,000 scrollback rows on every 16 ms frame.
    fn refresh_find(&mut self, ctx: &egui::Context, terminal: &Terminal) -> bool {
        const LIVE_FIND_COALESCE: std::time::Duration = std::time::Duration::from_millis(60);

        if !self.find_open || self.find_query.is_empty() {
            self.find_last_query.clear();
            self.find_cached_epoch = None;
            self.find_last_scan = None;
            if !self.find_hits.is_empty() {
                self.find_hits = Arc::default();
            }
            return false;
        }
        let epoch = terminal.content_epoch();
        let query_changed = self.find_query != self.find_last_query;
        if !query_changed && self.find_cached_epoch == Some(epoch) {
            return false;
        }
        let now = std::time::Instant::now();
        if !query_changed
            && let Some(last) = self.find_last_scan
            && let Some(rem) = LIVE_FIND_COALESCE.checked_sub(now.saturating_duration_since(last))
            && !rem.is_zero()
        {
            ctx.request_repaint_after(rem);
            return false;
        }
        self.find_hits = Arc::from(terminal.search(&self.find_query));
        self.find_cached_epoch = Some(epoch);
        self.find_last_scan = Some(now);
        if query_changed {
            self.find_last_query = self.find_query.clone();
            if let Some(last_idx) = self.find_hits.len().checked_sub(1) {
                self.find_active = last_idx;
                self.scroll_rest = 0.0;
                terminal.scroll_to_abs_line(self.find_hits[last_idx].abs_line);
                return true;
            }
            self.find_active = 0;
        } else if !self.find_hits.is_empty() {
            self.find_active = self.find_active.min(self.find_hits.len() - 1);
        }
        false
    }

    fn cached_or_snapshot(&mut self, terminal: &Terminal, palette: &Palette) -> Arc<Snapshot> {
        let key = SnapshotKey {
            epochs: terminal.render_epoch(),
            size: terminal.size(),
            palette: *palette,
        };
        if let Some((cached_key, snap)) = &self.cached_snapshot
            && (*cached_key == key
                || (terminal.is_sync_holding()
                    && cached_key.size == key.size
                    && cached_key.palette == key.palette))
        {
            return Arc::clone(snap);
        }
        let ansi = crate::terminal::ansi_palette(palette);
        let snap = Arc::new(terminal.snapshot(&ansi));
        self.cached_snapshot = Some((key, Arc::clone(&snap)));
        snap
    }
}

/// The grid inside the pane, past the gutters.
fn grid_rect(outer: Rect) -> Rect {
    Rect::from_min_max(
        outer.min + Vec2::new(LEFT_GUTTER, design::UNIT * 1.5),
        Pos2::new(
            (outer.right() - RIGHT_GUTTER).max(outer.left() + LEFT_GUTTER + 4.0),
            (outer.bottom() - design::UNIT * 0.5).max(outer.top() + design::UNIT * 2.0),
        ),
    )
}

/// Resizes the terminal to the cells that fit `rect`, telling it the cell size in pixels.
fn fit_grid(ui: &Ui, terminal: &mut Terminal, rect: Rect, cell: Vec2) {
    let ppp = ui.ctx().pixels_per_point().max(1.0);
    terminal.resize_with_pixels(
        GridSize {
            columns: sat_u16(rect.width() / cell.x).max(2),
            lines: sat_u16(rect.height() / cell.y).max(1),
        },
        (
            sat_u16((cell.x * ppp).round().max(1.0)),
            sat_u16((cell.y * ppp).round().max(1.0)),
        ),
    );
}

/// A program that asked for the mouse gets the right button too; Shift keeps it for the
/// menu, as it keeps the left button for selecting.
fn attach_menu(ui: &Ui, terminal: &Terminal, response: &Response) {
    let program_has_mouse = terminal.mode().intersects(TermMode::MOUSE_MODE)
        && !ui.input(|input| input.modifiers.shift);
    if !program_has_mouse {
        crate::shell::menu::attach(ui, response, crate::shell::menu::key::terminal(), || {
            crate::shell::menu::Target::Terminal {
                selection: terminal.selection_text(),
            }
        });
    }
}
