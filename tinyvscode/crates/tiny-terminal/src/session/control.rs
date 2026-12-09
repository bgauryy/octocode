//! What the app asks of a running terminal: input, size, scrolling, selection, and the events
//! its threads reported.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;

use alacritty_terminal::event::Event;
use alacritty_terminal::term::TermMode;

use super::{
    AnsiPalette, BackendMsg, GridSize, InternalEvent, SessionState, Terminal, window_size,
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
        Option<crate::image::ProgramRecord>,
        Option<i32>,
        &'static str,
    ) {
        self.images.lock().map_or((None, None, "unknown"), |s| {
            let ps = &s.program_status;
            (ps.dominant().cloned(), ps.last_exit_code, ps.phase.as_str())
        })
    }

    pub fn has_running_process(&self) -> bool {
        self.state == SessionState::Running && self.foreground_process.is_some()
    }

    #[cfg(test)]
    pub fn disconnected(&self) -> bool {
        self.state == SessionState::Disconnected
    }

    pub fn take_spawn_error(&mut self) -> Option<String> {
        self.spawn_error.take()
    }

    pub fn smart_title(&self, custom_title: Option<&str>, fallback_title: &str) -> String {
        let base = if let Some(custom) = custom_title.map(str::trim).filter(|s| !s.is_empty()) {
            match self.foreground_process.as_deref() {
                Some(proc_name) => format!("{custom} · {proc_name}"),
                None => custom.to_owned(),
            }
        } else if let Some(proc_name) = self.foreground_process.as_deref() {
            proc_name.to_owned()
        } else {
            self.osc_title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map_or_else(|| fallback_title.to_owned(), |osc| shorten_title(osc, 32))
        };
        if self.state == SessionState::Disconnected {
            format!("{base} (disconnected)")
        } else {
            base
        }
    }

    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        if self.state == SessionState::Disconnected {
            return;
        }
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
        self.state == SessionState::Exited
    }

    /// Monotonic counter incremented whenever PTY output, clear, or grid resize changes text.
    pub fn content_epoch(&self) -> u64 {
        self.output_seq
            .load(Ordering::Relaxed)
            .wrapping_add(self.layout_epoch.load(Ordering::Relaxed))
    }

    /// Tuple of `(output_seq, layout_epoch, selection_epoch)` for a view's `Snapshot` cache.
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

    /// Returns a cheaply-cloned decoded RGBA image for `image_id`, updating its LRU timestamp.
    pub fn image_decoded(&self, image_id: u32) -> Option<crate::image::DecodedImage> {
        self.images.lock().ok()?.get_decoded(image_id).cloned()
    }

    /// Returns whether `image_id` is still resident in this terminal's image store.
    pub fn has_image(&self, image_id: u32) -> bool {
        self.images.lock().is_ok_and(|s| s.has_image(image_id))
    }

    /// Retains only entries in `cache` whose image IDs remain resident in this terminal's store.
    pub fn retain_live_image_ids<V>(&self, cache: &mut HashMap<u32, V>) {
        if let Ok(store) = self.images.lock() {
            cache.retain(|id, _| store.has_image(*id));
        }
    }

    /// Handles what the reader thread reported since the last call. Returns `true` when at
    /// least one internal event was processed.
    pub fn pump(&mut self, palette: &AnsiPalette) -> bool {
        let mut changed = false;
        while let Ok(internal) = self.events.try_recv() {
            changed = true;
            match internal {
                InternalEvent::Vte(event) => self.on_vte_event(event, palette),
                InternalEvent::Cwd(cwd) => self.cwd = cwd,
                InternalEvent::ForegroundProc(fg) => self.foreground_process = fg,
                InternalEvent::Disconnected => {
                    self.state = SessionState::Disconnected;
                    self.foreground_process = None;
                    if let Ok(mut imgs) = self.images.lock() {
                        imgs.program_status.on_process_exit();
                    }
                }
                InternalEvent::SpawnFailed(msg) => {
                    self.state = SessionState::Exited;
                    self.foreground_process = None;
                    self.spawn_error = Some(msg);
                    if let Ok(mut imgs) = self.images.lock() {
                        imgs.program_status.on_process_exit();
                    }
                }
                InternalEvent::Exited => {
                    self.state = SessionState::Exited;
                    self.foreground_process = None;
                    if let Ok(mut imgs) = self.images.lock() {
                        imgs.program_status.on_process_exit();
                    }
                }
            }
        }
        changed
    }

    /// One event the parser raised: replies to the program, title, bell, clipboard, exit.
    fn on_vte_event(&mut self, event: Event, palette: &AnsiPalette) {
        match event {
            Event::PtyWrite(text) => self.write_protocol_reply(text.into_bytes()),
            Event::ClipboardStore(_, text) => self.clipboard_out = Some(text),
            Event::ColorRequest(index, format) => {
                let color = match u8::try_from(index) {
                    Ok(index) => super::palette::indexed(palette, index),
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
                self.state = SessionState::Exited;
                self.foreground_process = None;
                if let Ok(mut imgs) = self.images.lock() {
                    imgs.program_status.on_process_exit();
                }
            }
            _ => {}
        }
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
