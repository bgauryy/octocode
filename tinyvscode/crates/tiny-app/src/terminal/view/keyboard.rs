//! Keyboard, IME and clipboard events of a focused terminal, turned into bytes for the shell
//! or into the pane's own shortcuts.

use crate::terminal::TermMode;
use eframe::egui::{Event, ImeEvent, Key, Modifiers, Ui};

use super::keys::key_bytes_with_kitty;
use super::{TermView, is_mac_cmd};
use crate::terminal::session::Terminal;

/// The terminal modes that change what a key sends.
#[derive(Clone, Copy)]
struct KeyModes {
    app_cursor: bool,
    alt_screen: bool,
    kitty_keys: bool,
}

impl TermView {
    pub(super) fn keyboard_and_ime(&mut self, ui: &Ui, terminal: &mut Terminal) {
        let events = ui.input_mut(tiny_ui::input::take_text_events);
        let mode = terminal.mode();
        let modes = KeyModes {
            app_cursor: mode.contains(TermMode::APP_CURSOR),
            alt_screen: mode.contains(TermMode::ALT_SCREEN),
            kitty_keys: mode.contains(TermMode::DISAMBIGUATE_ESC_CODES),
        };

        for event in events {
            match event {
                Event::Ime(ime) => match ime {
                    ImeEvent::Preedit { text, .. } => {
                        self.ime_preedit = text;
                    }
                    ImeEvent::Commit(text) => {
                        self.ime_preedit.clear();
                        if !text.is_empty() {
                            self.scroll_rest = 0.0;
                            terminal.scroll_to_bottom();
                            terminal.write(text.into_bytes());
                        }
                    }
                    _ => {}
                },
                Event::Text(text) => {
                    // Ignore duplicate `Event::Text` while an IME composition is actively open.
                    if !self.ime_preedit.is_empty() {
                        continue;
                    }
                    let alt = ui.input(|input| input.modifiers.alt) && !cfg!(target_os = "macos");
                    let mut bytes = Vec::with_capacity(text.len() + 1);
                    if alt {
                        bytes.push(0x1b);
                    }
                    bytes.extend_from_slice(text.as_bytes());
                    self.scroll_rest = 0.0;
                    terminal.scroll_to_bottom();
                    terminal.write(bytes);
                }
                Event::Paste(text) => {
                    self.ime_preedit.clear();
                    self.scroll_rest = 0.0;
                    terminal.scroll_to_bottom();
                    terminal.paste(&text);
                }
                Event::Copy => match terminal.selection_text() {
                    Some(text) => {
                        ui.ctx().copy_text(text);
                        terminal.clear_selection();
                    }
                    None if !cfg!(target_os = "macos") => terminal.write(vec![0x03]),
                    None => {}
                },
                Event::Cut if !cfg!(target_os = "macos") => terminal.write(vec![0x18]),
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => self.key_pressed(terminal, key, modifiers, modes),
                _ => {}
            }
        }
    }

    /// A key press: the pane's shortcuts first, then the bytes the key sends.
    fn key_pressed(
        &mut self,
        terminal: &Terminal,
        key: Key,
        modifiers: Modifiers,
        modes: KeyModes,
    ) {
        if !self.ime_preedit.is_empty() && matches!(key, Key::Escape) {
            self.ime_preedit.clear();
            return;
        }
        if self.find_open && matches!(key, Key::Escape) && modifiers.is_none() {
            self.find_open = false;
            return;
        }
        if self.pane_shortcut(terminal, key, modifiers) {
            return;
        }
        if let Some(seq) = shell_editing_bytes(key, modifiers, modes) {
            self.scroll_rest = 0.0;
            terminal.scroll_to_bottom();
            terminal.write(seq);
            return;
        }
        if let Some(bytes) =
            key_bytes_with_kitty(key, modifiers, modes.app_cursor, modes.kitty_keys)
        {
            self.scroll_rest = 0.0;
            terminal.scroll_to_bottom();
            terminal.write(bytes);
        }
    }

    /// Ergonomic terminal shortcuts: Find (Cmd+F), Clear (Cmd+K / Ctrl+Shift+K), and jump
    /// between prompts (Cmd+Up/Down / Ctrl+Shift+Up/Down). Returns whether `key` was one.
    fn pane_shortcut(&mut self, terminal: &Terminal, key: Key, modifiers: Modifiers) -> bool {
        let mac_cmd = is_mac_cmd(modifiers);
        if (mac_cmd && !modifiers.shift && key == Key::F)
            || (modifiers.ctrl && modifiers.shift && key == Key::H)
        {
            self.open_find();
            return true;
        }
        let clear_combo = if modifiers.shift {
            modifiers.ctrl
        } else {
            mac_cmd
        };
        if key == Key::K && clear_combo {
            self.scroll_rest = 0.0;
            terminal.clear();
            return true;
        }
        if (mac_cmd || (modifiers.ctrl && modifiers.shift))
            && matches!(key, Key::ArrowUp | Key::ArrowDown)
        {
            self.scroll_rest = 0.0;
            terminal.jump_prompt(key == Key::ArrowUp);
            return true;
        }
        false
    }
}

/// macOS line and word editing of the shell's prompt when not inside a full-screen TUI app:
/// Cmd+Backspace/Left/Right for the line, Option+Left/Right for words.
fn shell_editing_bytes(key: Key, modifiers: Modifiers, modes: KeyModes) -> Option<&'static [u8]> {
    if is_mac_cmd(modifiers) && !modes.alt_screen && !modes.kitty_keys {
        let line_seq: Option<&'static [u8]> = match key {
            Key::Backspace => Some(b"\x15"),
            Key::ArrowLeft => Some(b"\x01"),
            Key::ArrowRight => Some(b"\x05"),
            _ => None,
        };
        if line_seq.is_some() {
            return line_seq;
        }
    }
    if modifiers.alt
        && !modifiers.shift
        && !modifiers.ctrl
        && !modifiers.command
        && !modes.alt_screen
        && !modes.app_cursor
        && !modes.kitty_keys
    {
        return match key {
            Key::ArrowLeft => Some(b"\x1bb"),
            Key::ArrowRight => Some(b"\x1bf"),
            _ => None,
        };
    }
    None
}
