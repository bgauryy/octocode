//! What the app asks of a running terminal: input, size, scrolling, selection, and the events
//! its threads reported.

use std::borrow::Cow;
use std::path::Path;
use std::sync::atomic::Ordering;

use alacritty_terminal::event::Event;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;

use super::{
    BackendMsg, GridSize, InternalEvent, Palette, Terminal, grid_i32, line_i32, visible_point,
    window_size,
};

impl Terminal {
    /// Marks this terminal to terminate its underlying daemon PTY process on close (used when
    /// the user explicitly closes or trashes a terminal tab, as opposed to restarting the window).
    pub fn mark_kill_on_close(&mut self) {
        self.kill_on_drop = true;
    }

    pub fn daemon_id(&self) -> Option<u64> {
        let id = self.daemon_id.load(Ordering::Acquire);
        (id > 0).then_some(id)
    }

    pub fn shell_pid(&self) -> Option<u32> {
        let pid = self.shell_pid.load(Ordering::Acquire);
        (pid > 0).then_some(pid)
    }

    pub fn output_seq(&self) -> u64 {
        self.output_seq.load(Ordering::Relaxed)
    }

    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    #[cfg(test)]
    pub fn osc_title(&self) -> Option<&str> {
        self.osc_title.as_deref()
    }

    pub fn foreground_process(&self) -> Option<&str> {
        self.foreground_process.as_deref()
    }

    pub fn program_status_snapshot(
        &self,
    ) -> (
        Option<crate::terminal::image::ProgramRecord>,
        Option<i32>,
        &'static str,
    ) {
        self.images.lock().map_or((None, None, "unknown"), |s| {
            let ps = &s.program_status;
            (ps.dominant().cloned(), ps.last_exit_code, ps.phase.as_str())
        })
    }

    pub fn has_running_process(&self) -> bool {
        !self.exited && self.foreground_process.is_some()
    }

    pub fn smart_title(&self, custom_title: Option<&str>, fallback_title: &str) -> String {
        if let Some(custom) = custom_title.map(str::trim).filter(|s| !s.is_empty()) {
            return match self.foreground_process.as_deref() {
                Some(proc_name) => format!("{custom} · {proc_name}"),
                None => custom.to_owned(),
            };
        }
        if let Some(proc_name) = self.foreground_process.as_deref() {
            return proc_name.to_owned();
        }
        self.osc_title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| fallback_title.to_owned(), |osc| shorten_title(osc, 32))
    }

    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let cow = bytes.into();
        let saw_newline = cow.contains(&b'\r') || cow.contains(&b'\n');
        if let Ok(mut imgs) = self.images.lock() {
            imgs.program_status.on_user_input();
        }
        let _ = self.backend_tx.send(BackendMsg::Input(cow));
        if saw_newline {
            let _ = self.backend_tx.send(BackendMsg::CheckForeground);
        }
    }

    fn write_protocol_reply(&self, bytes: Vec<u8>) {
        let _ = self.backend_tx.send(BackendMsg::Input(bytes.into()));
    }

    /// Pastes text, bracketed when the application asked for that.
    pub fn paste(&self, text: &str) {
        if self.mode().contains(TermMode::BRACKETED_PASTE) {
            let clean = text.replace("\x1b[201~", "");
            self.write(format!("\x1b[200~{clean}\x1b[201~").into_bytes());
        } else {
            self.write(text.replace("\r\n", "\r").replace('\n', "\r").into_bytes());
        }
    }

    #[cfg(test)]
    pub fn resize(&mut self, size: GridSize) {
        let px = *self.cell_pixels.lock().unwrap();
        self.resize_with_pixels(size, px);
    }

    pub fn resize_with_pixels(&mut self, size: GridSize, cell_px: (u16, u16)) {
        if size.columns == 0 || size.lines == 0 {
            return;
        }
        let cell_px = (cell_px.0.max(1), cell_px.1.max(1));
        let mut stored_px = self
            .cell_pixels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if size == self.size && *stored_px == cell_px {
            return;
        }
        *stored_px = cell_px;
        drop(stored_px);
        if size != self.size {
            self.size = size;
            self.term.lock().resize(size);
            self.layout_epoch.fetch_add(1, Ordering::Relaxed);
        }
        let _ = self
            .backend_tx
            .send(BackendMsg::Resize(window_size(size, cell_px)));
    }

    pub fn size(&self) -> GridSize {
        self.size
    }

    pub fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    pub fn exited(&self) -> bool {
        self.exited
    }

    /// Monotonic counter incremented whenever PTY output, clear, or grid resize changes text.
    pub fn content_epoch(&self) -> u64 {
        self.output_seq
            .load(Ordering::Relaxed)
            .wrapping_add(self.layout_epoch.load(Ordering::Relaxed))
    }

    /// Tuple of `(output_seq, layout_epoch, selection_epoch)` for `TermView`'s `Snapshot` cache.
    pub fn render_epoch(&self) -> (u64, u64, u64) {
        (
            self.output_seq.load(Ordering::Relaxed),
            self.layout_epoch.load(Ordering::Relaxed),
            self.selection_epoch.load(Ordering::Relaxed),
        )
    }

    /// Whether DEC mode `2026` synchronized output is currently holding mid-frame updates.
    pub fn is_sync_holding(&self) -> bool {
        self.sync_gate.is_holding()
    }

    /// Whether new output or a bell arrived while this terminal was hidden or scrolled up.
    pub fn has_unread_output(&self) -> bool {
        self.bell || self.output_seq.load(Ordering::Relaxed) != self.seen_output_seq
    }

    pub fn mark_output_seen(&mut self) {
        self.seen_output_seq = self.output_seq.load(Ordering::Relaxed);
        self.unread_woke.store(false, Ordering::Relaxed);
        self.bell = false;
    }

    /// Says whether the terminal is drawn. A hidden terminal keeps running and keeps its
    /// screen up to date, but its output no longer asks for a repaint.
    pub fn set_visible(&self, visible: bool) {
        self.visible.store(visible, Ordering::Relaxed);
    }

    pub fn take_clipboard(&mut self) -> Option<String> {
        self.clipboard_out.take()
    }

    /// Resolves or uploads an inline image texture for `image_id` on the UI thread.
    pub fn image_texture(&self, ctx: &egui::Context, image_id: u32) -> Option<egui::TextureHandle> {
        self.images.lock().ok()?.texture_for(ctx, image_id)
    }

    /// Handles what the reader thread reported since the last call. Call once per frame.
    pub fn pump(&mut self, palette: &Palette) {
        while let Ok(internal) = self.events.try_recv() {
            match internal {
                InternalEvent::Vte(event) => self.on_vte_event(event, palette),
                InternalEvent::Cwd(cwd) => self.cwd = cwd,
                InternalEvent::ForegroundProc(fg) => self.foreground_process = fg,
                InternalEvent::Exited => {
                    self.exited = true;
                    self.foreground_process = None;
                    if let Ok(mut imgs) = self.images.lock() {
                        imgs.program_status.on_process_exit();
                    }
                }
            }
        }
    }

    /// One event the parser raised: replies to the program, title, bell, clipboard, exit.
    fn on_vte_event(&mut self, event: Event, palette: &Palette) {
        match event {
            Event::PtyWrite(text) => self.write_protocol_reply(text.into_bytes()),
            Event::ClipboardStore(_, text) => self.clipboard_out = Some(text),
            Event::ColorRequest(index, format) => {
                let color = match u8::try_from(index) {
                    Ok(index) => palette.indexed(index),
                    Err(_) if index == 257 => palette.background,
                    Err(_) => palette.foreground,
                };
                self.write_protocol_reply(format(color).into_bytes());
            }
            Event::TextAreaSizeRequest(format) => {
                let px = *self
                    .cell_pixels
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                self.write_protocol_reply(format(window_size(self.size, px)).into_bytes());
            }
            Event::Title(title) => {
                self.osc_title = (!title.trim().is_empty()).then_some(title);
            }
            Event::ResetTitle => {
                self.osc_title = None;
            }
            Event::Bell => {
                self.bell = true;
            }
            Event::Exit | Event::ChildExit(_) => {
                self.exited = true;
                self.foreground_process = None;
                if let Ok(mut imgs) = self.images.lock() {
                    imgs.program_status.on_process_exit();
                }
            }
            _ => {}
        }
    }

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
        // Current top-of-screen line is `-current_offset` (or prompt anchor row 1 = `1 - current_offset`).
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

fn shorten_title(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}
