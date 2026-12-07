//! The mouse over a terminal: hyperlinks, reports to a program that tracks the mouse, or
//! selection and scrolling.

use alacritty_terminal::selection::SelectionType;
use alacritty_terminal::term::TermMode;
use eframe::egui::{self, CursorIcon, Event, Key, Modifiers, Pos2, Rect, Response, Ui, Vec2};

use super::keys::{MOUSE_MOVED, MOUSE_WHEEL_DOWN, MOUSE_WHEEL_UP, key_bytes, mouse_report};
use super::{TermView, sat_i32, sat_u16, sat_usize};
use crate::terminal::session::{Snapshot, Terminal};

impl TermView {
    pub(super) fn mouse(
        &mut self,
        ui: &Ui,
        terminal: &mut Terminal,
        response: &Response,
        rect: Rect,
        cell: Vec2,
        snapshot: &Snapshot,
    ) {
        let lines = terminal.size().lines;
        let cell_at = |pos: Pos2| {
            let column = sat_u16(((pos.x - rect.left()) / cell.x).max(0.0));
            let line = sat_u16(((pos.y - rect.top()) / cell.y).max(0.0));
            (line.min(lines.saturating_sub(1)), column)
        };

        // `Cmd+Click` (macOS) / `Ctrl+Click` (Linux/Windows) opens OSC 8 hyperlinks.
        let link_mod = ui.input(|i| i.modifiers.command);
        if link_mod
            && let Some(pos) = response.hover_pos()
            && rect.contains(pos)
        {
            let (line, column) = cell_at(pos);
            if let Some(uri) = hyperlink_at(snapshot, line, column) {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                response.clone().on_hover_text(uri);
                if response.clicked() {
                    self.clicked_link = Some(uri.to_owned());
                    return;
                }
            }
        }

        let mode = terminal.mode();
        if mode.intersects(TermMode::MOUSE_MODE) && !ui.input(|input| input.modifiers.shift) {
            self.report_mouse(ui, terminal, response, rect, &cell_at, cell.y);
            return;
        }
        if let Some(pos) = response.interact_pointer_pos() {
            let (line, column) = cell_at(pos);
            if response.triple_clicked() {
                terminal.select_start(line, column, SelectionType::Lines);
            } else if response.double_clicked() {
                terminal.select_start(line, column, SelectionType::Semantic);
            } else if response.drag_started() {
                terminal.select_start(line, column, SelectionType::Simple);
            } else if response.dragged() {
                terminal.select_to(line, column);
            } else if response.clicked() {
                terminal.clear_selection();
            }
        }
        if response.hovered() {
            self.scroll_wheel(ui, terminal, cell.y);
        }
    }

    /// Reports buttons, motion and the wheel to a program that asked for the mouse.
    fn report_mouse(
        &mut self,
        ui: &Ui,
        terminal: &Terminal,
        response: &Response,
        rect: Rect,
        cell_at: &dyn Fn(Pos2) -> (u16, u16),
        cell_height: f32,
    ) {
        let mode = terminal.mode();
        let sgr = mode.contains(TermMode::SGR_MOUSE);
        let send = |code: u8, (line, column): (u16, u16), pressed: bool| {
            if let Some(bytes) = mouse_report(code, column, line, pressed, sgr) {
                terminal.write(bytes);
            }
        };
        let events = ui.input(|input| input.events.clone());
        for event in events {
            match event {
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } if rect.contains(pos) => {
                    let code = match button {
                        egui::PointerButton::Primary => 0,
                        egui::PointerButton::Middle => 1,
                        egui::PointerButton::Secondary => 2,
                        _ => continue,
                    };
                    send(code, cell_at(pos), pressed);
                }
                Event::PointerMoved(pos) if rect.contains(pos) => {
                    let Some(code) = motion_code(ui, mode) else {
                        continue;
                    };
                    let cell = cell_at(pos);
                    if self.reported_cell != Some(cell) {
                        self.reported_cell = Some(cell);
                        send(code, cell, true);
                    }
                }
                _ => {}
            }
        }
        if let Some(pos) = response.hover_pos() {
            let delta = ui.input(|input| input.smooth_scroll_delta.y);
            self.scroll_rest += delta / cell_height;
            let lines = self.scroll_rest.trunc();
            self.scroll_rest -= lines;
            let code = if lines > 0.0 {
                MOUSE_WHEEL_UP
            } else {
                MOUSE_WHEEL_DOWN
            };
            for _ in 0..sat_usize(lines.abs()) {
                send(code, cell_at(pos), true);
            }
        }
    }

    /// The wheel over a terminal no program tracks the mouse in: arrow keys for a full-screen
    /// program that asked for them, else scrolling through the scrollback.
    fn scroll_wheel(&mut self, ui: &Ui, terminal: &Terminal, cell_height: f32) {
        let delta = ui.input(|input| input.smooth_scroll_delta.y);
        if delta == 0.0 {
            return;
        }
        self.scroll_rest += delta / cell_height;
        let lines = self.scroll_rest.trunc();
        self.scroll_rest -= lines;
        let lines = sat_i32(lines);
        let mode = terminal.mode();
        if lines != 0
            && mode.contains(TermMode::ALT_SCREEN)
            && mode.contains(TermMode::ALTERNATE_SCROLL)
        {
            let key = if lines > 0 {
                Key::ArrowUp
            } else {
                Key::ArrowDown
            };
            let app_cursor = mode.contains(TermMode::APP_CURSOR);
            if let Some(bytes) = key_bytes(key, Modifiers::NONE, app_cursor) {
                terminal.write(bytes.repeat(lines.unsigned_abs() as usize));
            }
        } else if lines != 0 {
            terminal.scroll(lines);
        }
    }
}

/// The report code of a pointer move: the held button plus [`MOUSE_MOVED`] when the program
/// tracks drags, 3 plus it when it tracks all motion, `None` when it wants neither.
fn motion_code(ui: &Ui, mode: TermMode) -> Option<u8> {
    let held = ui.input(|input| {
        if input.pointer.primary_down() {
            Some(0)
        } else if input.pointer.middle_down() {
            Some(1)
        } else if input.pointer.secondary_down() {
            Some(2)
        } else {
            None
        }
    });
    match held {
        Some(button) if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) => {
            Some(button + MOUSE_MOVED)
        }
        None if mode.contains(TermMode::MOUSE_MOTION) => Some(3 + MOUSE_MOVED),
        _ => None,
    }
}

fn hyperlink_at(snapshot: &Snapshot, line: u16, column: u16) -> Option<&str> {
    let runs = snapshot.rows.get(usize::from(line))?;
    runs.iter()
        .find(|r| column >= r.column && column < r.column + r.width)
        .and_then(|r| r.hyperlink.as_deref())
}
