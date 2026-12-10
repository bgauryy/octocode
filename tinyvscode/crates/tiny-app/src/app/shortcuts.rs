//! Keyboard shortcuts taken before the widgets see them.

use eframe::egui::{self, Key, Modifiers, Ui};

use super::App;
use super::actions::{Action, BottomView};
use super::tabs::Tab;
use crate::shell::commands::keymap::{Press, same_press};
use crate::shell::commands::{Keymap, Keys, Scope};

/// Whether a key went down in this frame.
fn key_down(ui: &Ui) -> bool {
    ui.input(|input| {
        input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::Key { pressed: true, .. }))
    })
}

/// Cmd+1 … Cmd+9 switch to the terminal tab of that number.
const DIGITS: [Key; 9] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

/// Actions on the editor's own text, which another focused text box or the terminal keeps for
/// itself.
fn edits_editor_text(action: &Action) -> bool {
    matches!(
        action,
        Action::Undo
            | Action::Redo
            | Action::AddNextOccurrence
            | Action::Edit(_)
            | Action::Format { .. }
            | Action::Fold(_)
    )
}

impl App {
    pub(super) fn shortcuts(&mut self, ui: &Ui) {
        // A question takes no shortcuts: Cmd+W would put another question in its place, and
        // the command palette would open over it.
        // Nor does the Keyboard Shortcuts page while it waits for the new keys of a command.
        if self.question_open() || Keymap::recording(ui.ctx()) {
            return;
        }
        // The open context menu owns Escape before the editor or terminal takes keyboard input.
        if self.menu.is_some()
            && self.overlay.is_none()
            && ui.input_mut(|input| tiny_ui::input::take_key(input, Modifiers::NONE, Key::Escape))
        {
            self.menu = None;
            crate::shell::menu::publish(ui.ctx(), None);
            return;
        }
        // Some shortcuts are shell keys while a terminal has focus: outside macOS the ones
        // on Ctrl (Ctrl+P, Ctrl+W), on macOS only the ones on the Control key (Ctrl+R).
        let mac = cfg!(target_os = "macos");
        let shell_has_keys = self.terminal_focused && !mac;
        let yields =
            |keys: Keys| self.terminal_focused && keys.shell_first && (!mac || keys.modifiers.ctrl);
        let pressed = |modifiers: Modifiers, key: Key| {
            ui.input_mut(|input| tiny_ui::input::take_key(input, modifiers, key))
        };
        // Undo and redo belong to the editor's text, and to nothing when no text box has the
        // keyboard. Another text box with it (the commit message, a search, a prompt) keeps
        // its own undo, and the terminal gets the keys as typed.
        let editor_widget = match self.tabs.get(self.active_tab) {
            Some(Tab::Editor(editor)) => editor.view.widget,
            _ => None,
        };
        let text_box = ui.ctx().memory(egui::Memory::focused).is_some_and(|id| {
            Some(id) != editor_widget
                && egui::text_edit::TextEditState::load(ui.ctx(), id).is_some()
        });
        let undo_elsewhere = self.terminal_focused || text_box || self.overlay.is_some();
        // A scoped shortcut reaches nothing outside its place: F2 renames the row selected
        // in the Files view or the symbol at the caret, and is typed anywhere else.
        let tree_keys = crate::editor::files::tree_focused(ui.ctx()) && !self.terminal_focused;
        let editor_keys =
            !undo_elsewhere && editor_widget.is_some_and(|id| ui.ctx().memory(|m| m.has_focus(id)));
        let keymap = Keymap::current(ui.ctx());
        // A two-key shortcut: its first press waits here for the second.
        let waiting = Keymap::pending(ui.ctx());
        if waiting.is_some() && !key_down(ui) {
            return;
        }
        let mut second = false;
        for (command, keys) in keymap.ordered() {
            if yields(*keys) {
                continue;
            }
            let in_scope = match command.scope {
                Scope::Any => true,
                Scope::Editor => editor_keys,
                Scope::Files => tree_keys,
                Scope::Terminal => self.terminal_focused,
            };
            if !in_scope {
                continue;
            }
            let action = (command.action)();
            if undo_elsewhere && edits_editor_text(&action) {
                continue;
            }
            let first = (keys.modifiers, keys.key);
            match (waiting, keys.then) {
                (None, None) => {
                    if pressed(first.0, first.1) {
                        self.actions.push(action);
                    }
                }
                (None, Some(_)) => {
                    if pressed(first.0, first.1) {
                        Keymap::set_pending(ui.ctx(), Some(first));
                    }
                }
                (Some(waiting), Some((modifiers, key))) => {
                    if !second && same_press(waiting, first) && pressed(modifiers, key) {
                        self.actions.push(action);
                        second = true;
                    }
                }
                (Some(_), None) => {}
            }
        }
        if let Some(first) = waiting {
            self.end_two_key_shortcut(ui, first, second);
            return;
        }
        // Redo's other key: Ctrl+Shift+Z where the default is Ctrl+Y, and the reverse.
        let other_redo = if mac {
            pressed(Modifiers::COMMAND, Key::Y)
        } else {
            pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
        };
        if !undo_elsewhere && other_redo {
            self.actions.push(Action::Redo);
        }
        for (index, key) in DIGITS.into_iter().enumerate() {
            if index < self.terminals.len() && pressed(Modifiers::COMMAND, key) {
                self.active_terminal = index;
                self.bottom_view = BottomView::Terminal;
                self.show_terminal = true;
                self.focus_terminal = true;
            }
        }
        self.plugin_shortcuts(ui, editor_widget, shell_has_keys);
    }

    /// The second press of a two-key shortcut came: it ran a command (`found`) or it is not
    /// one. Either way the press is used up, so it is not typed into the text.
    fn end_two_key_shortcut(&mut self, ui: &Ui, first: Press, found: bool) {
        Keymap::set_pending(ui.ctx(), None);
        let cancelled = ui.input(|input| input.key_pressed(Key::Escape));
        ui.input_mut(|input| {
            input
                .events
                .retain(|event| !matches!(event, egui::Event::Key { .. } | egui::Event::Text(_)));
        });
        if !found && !cancelled {
            let keys = Keys {
                modifiers: first.0,
                key: first.1,
                shell_first: false,
                then: None,
            };
            let text = format!("No command is on {} and that key", keys.label());
            self.notify(text, false);
        }
    }

    fn plugin_shortcuts(&mut self, ui: &Ui, editor_widget: Option<egui::Id>, shell_has_keys: bool) {
        use std::collections::BTreeMap;
        use tiny_core::plugin::manifest::KeyWhen;
        let editor_focused = editor_widget.is_some_and(|id| ui.ctx().memory(|m| m.has_focus(id)));
        let tree_focused = crate::editor::files::tree_focused(ui.ctx()) && !self.terminal_focused;

        let mut bindings = Vec::new();
        for (idx, plugin) in self.plugins.iter().enumerate() {
            if !plugin.is_enabled() || plugin.manifest.keybindings.is_empty() {
                continue;
            }
            let titles: BTreeMap<&str, &str> = plugin
                .commands()
                .iter()
                .map(|c| (c.id.as_str(), c.title.as_str()))
                .collect();
            bindings.extend(crate::host::keys::resolve_plugin_bindings(
                idx,
                &plugin.id,
                plugin.name(),
                &plugin.manifest.keybindings,
                &titles,
                &self.config.keys,
            ));
        }
        for bound in bindings {
            if bound.keys.shell_first && shell_has_keys {
                continue;
            }
            let context_ok = match bound.when {
                KeyWhen::Always => true,
                KeyWhen::Editor => editor_focused,
                KeyWhen::Files => tree_focused,
                KeyWhen::Terminal => self.terminal_focused,
            };
            if context_ok
                && ui.input_mut(|i| {
                    tiny_ui::input::take_key(i, bound.keys.modifiers, bound.keys.key)
                })
            {
                self.actions.push(Action::RunPlugin {
                    plugin: bound.plugin_index,
                    command: bound.command,
                    title: bound.title,
                });
            }
        }
    }
}
