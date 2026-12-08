//! Keyboard shortcuts taken before the widgets see them.

use eframe::egui::{self, Key, Modifiers, Ui};

use super::App;
use super::actions::{Action, BottomView, OnActive};
use super::tabs::Tab;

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

impl App {
    pub(super) fn shortcuts(&mut self, ui: &Ui) {
        // A question takes no shortcuts: Cmd+W would put another question in its place, and
        // the command palette would open over it.
        if self.question_open() {
            return;
        }
        // Outside macOS some shortcuts are shell keys while a terminal has focus.
        let shell_has_keys = self.terminal_focused && !cfg!(target_os = "macos");
        let pressed = |modifiers: Modifiers, key: Key| {
            ui.input_mut(|input| input.consume_key(modifiers, key))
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
        let keymap = crate::shell::commands::Keymap::current(ui.ctx());
        for (command, keys) in keymap.ordered() {
            if keys.shell_first && shell_has_keys {
                continue;
            }
            let action = (command.action)();
            if undo_elsewhere
                && matches!(
                    action,
                    Action::Undo
                        | Action::Redo
                        | Action::AddNextOccurrence
                        | Action::Edit(_)
                        | Action::Format { .. }
                        | Action::Fold(_)
                )
            {
                continue;
            }
            // F2 renames the row selected in the Files view, and reaches nothing else: the
            // terminal and text boxes get it as typed.
            let tree_keys = crate::editor::files::tree_focused(ui.ctx()) && !self.terminal_focused;
            if matches!(action, Action::OnActive(OnActive::Rename)) && !tree_keys {
                continue;
            }
            if pressed(keys.modifiers, keys.key) {
                self.actions.push(action);
            }
        }
        // Redo's other key, as in most editors outside macOS (and in egui's text boxes).
        if !undo_elsewhere && pressed(Modifiers::COMMAND, Key::Y) {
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

    fn plugin_shortcuts(&mut self, ui: &Ui, editor_widget: Option<egui::Id>, shell_has_keys: bool) {
        use std::collections::BTreeMap;
        use tiny_plugin::manifest::KeyWhen;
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
            if context_ok && ui.input_mut(|i| i.consume_key(bound.keys.modifiers, bound.keys.key)) {
                self.actions.push(Action::RunPlugin {
                    plugin: bound.plugin_index,
                    command: bound.command,
                    title: bound.title,
                });
            }
        }
    }
}
