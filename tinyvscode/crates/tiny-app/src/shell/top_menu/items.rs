//! Top-level menu builders: `File`, `Edit`, `Selection` here; `View`..`Help` in `views_menu`.

#[path = "views_menu.rs"]
mod views_menu;

use eframe::egui::{self, Ui};
use tiny_core::config::RecentEntry;

use crate::app::{Action, App, Clip, Tab};
use tiny_ui::design;
use tiny_ui::icons;

pub(super) fn cmd_item(
    ui: &mut Ui,
    cmd_title: &str,
    label: &str,
    enabled: bool,
    out: &mut Vec<Action>,
) {
    let Some(cmd) = crate::shell::commands::find(cmd_title) else {
        return;
    };
    let keys = crate::shell::commands::Keymap::label_in(ui.ctx(), cmd);
    if design::menu_item(ui, label, keys, enabled).clicked() {
        out.push((cmd.action)());
        ui.close();
    }
}

pub(super) fn check_item(
    ui: &mut Ui,
    checked: bool,
    cmd_title: Option<&str>,
    label: &str,
    act: Action,
    out: &mut Vec<Action>,
) {
    let keys = cmd_title
        .and_then(crate::shell::commands::find)
        .map(|command| crate::shell::commands::Keymap::label_in(ui.ctx(), command))
        .unwrap_or_default();
    if ui.add(design::menu_entry(label, keys, checked)).clicked() {
        out.push(act);
        ui.close();
    }
}

/// The shortcut of a clipboard entry: the platform's command key and `key`, written as every
/// other shortcut of the menus is.
fn clip_keys(key: egui::Key) -> String {
    crate::shell::commands::Keys {
        modifiers: egui::Modifiers::COMMAND,
        key,
        shell_first: false,
        then: None,
    }
    .label()
}

impl App {
    pub(super) fn populate_top_menu_section(&mut self, ui: &mut Ui, section: &str) {
        let mut actions = Vec::new();
        match section {
            "File" => self.menu_file(ui, &mut actions),
            "Edit" => self.menu_edit(ui, &mut actions),
            "Selection" => self.menu_selection(ui, &mut actions),
            "View" => self.menu_view(ui, &mut actions),
            "Go" => self.menu_go(ui, &mut actions),
            "Run" => self.menu_run(ui, &mut actions),
            "Terminal" => self.menu_terminal(ui, &mut actions),
            "Window" => self.menu_window(ui, &mut actions),
            "Help" => Self::menu_help(ui, &mut actions),
            _ => {}
        }
        self.actions.extend(actions);
    }

    fn menu_file(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        let has_ws = !self.workspace_spec.is_empty();
        let has_editor = matches!(self.tabs.get(self.active_tab), Some(Tab::Editor(_)));
        cmd_item(ui, "File: New File…", "New File…", has_ws, out);
        cmd_item(ui, "File: New Folder…", "New Folder…", has_ws, out);
        cmd_item(ui, "File: New Window", "New Window", true, out);
        design::menu_separator(ui);
        cmd_item(ui, "File: Open…", "Open…", true, out);
        cmd_item(ui, "File: Open Folder…", "Open Folder…", true, out);
        cmd_item(
            ui,
            "File: Open Workspace from File…",
            "Open Workspace from File…",
            true,
            out,
        );
        self.submenu_open_recent(ui, out);
        design::menu_separator(ui);
        cmd_item(
            ui,
            "File: Add Folder to Workspace…",
            "Add Folder to Workspace…",
            true,
            out,
        );
        cmd_item(
            ui,
            "File: Save Workspace As…",
            "Save Workspace As…",
            has_ws,
            out,
        );
        cmd_item(
            ui,
            "File: Duplicate Workspace",
            "Duplicate Workspace",
            has_ws,
            out,
        );
        design::menu_separator(ui);
        cmd_item(ui, "File: Save", "Save", has_editor, out);
        cmd_item(ui, "File: Save As…", "Save As…", has_editor, out);
        cmd_item(ui, "File: Save All", "Save All", !self.tabs.is_empty(), out);
        check_item(
            ui,
            self.autosave_on(),
            Some("File: Toggle Auto Save"),
            "Auto Save",
            Action::ToggleAutoSave,
            out,
        );
        design::menu_separator(ui);
        cmd_item(ui, "Preferences: Open Settings", "Settings…", true, out);
        cmd_item(
            ui,
            "Preferences: Open Keyboard Shortcuts",
            "Keyboard Shortcuts…",
            true,
            out,
        );
        cmd_item(
            ui,
            "Preferences: Open Settings (TOML)",
            "Open Settings (TOML)",
            true,
            out,
        );
        design::menu_separator(ui);
        cmd_item(ui, "File: Revert File", "Revert File", has_editor, out);
        cmd_item(
            ui,
            "View: Close Tab",
            "Close Editor",
            !self.tabs.is_empty(),
            out,
        );
        cmd_item(ui, "File: Close Folder", "Close Folder", has_ws, out);
        cmd_item(ui, "Window: Close Window", "Close Window", true, out);
    }

    fn submenu_open_recent(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        design::submenu(ui, "Open Recent", |ui| {
            ui.set_min_width(240.0);
            cmd_item(
                ui,
                "File: Open Recent…",
                "Switch Project / Workspace…",
                true,
                out,
            );
            let recent: Vec<RecentEntry> = self
                .store
                .as_ref()
                .and_then(|s| s.recent_entries().ok())
                .unwrap_or_default();
            if !recent.is_empty() {
                design::menu_separator(ui);
                for entry in recent.iter().take(10) {
                    let prefix = if entry.pinned {
                        format!("{} {}", icons::PIN, entry.label)
                    } else {
                        entry.label.clone()
                    };
                    if design::menu_item(ui, &prefix, String::new(), true)
                        .on_hover_text(&entry.subtitle)
                        .clicked()
                    {
                        out.push(Action::SwitchWorkspace(entry.spec.clone()));
                        ui.close();
                    }
                }
                design::menu_separator(ui);
                if design::menu_item(ui, "Clear Recently Opened", String::new(), true).clicked() {
                    out.push(Action::ClearRecent);
                    ui.close();
                }
            }
        });
    }

    fn menu_edit(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        // A focused text field (the chat composer, a search box) takes the clipboard too.
        let has_editor = matches!(self.tabs.get(self.active_tab), Some(Tab::Editor(_)))
            || crate::app::last_text_focus(ui.ctx()).is_some();
        cmd_item(ui, "Edit: Undo", "Undo", true, out);
        cmd_item(ui, "Edit: Redo", "Redo", true, out);
        design::menu_separator(ui);
        if ui
            .add_enabled(
                has_editor,
                design::menu_entry("Cut", clip_keys(egui::Key::X), false),
            )
            .clicked()
        {
            out.push(Action::Clipboard(Clip::Cut));
            ui.close();
        }
        if ui
            .add_enabled(
                has_editor,
                design::menu_entry("Copy", clip_keys(egui::Key::C), false),
            )
            .clicked()
        {
            out.push(Action::Clipboard(Clip::Copy));
            ui.close();
        }
        if ui
            .add_enabled(
                has_editor,
                design::menu_entry("Paste", clip_keys(egui::Key::V), false),
            )
            .clicked()
        {
            out.push(Action::Clipboard(Clip::Paste));
            ui.close();
        }
        design::menu_separator(ui);
        cmd_item(ui, "Search: Find in Files", "Find in Files…", true, out);
        cmd_item(
            ui,
            "File: Undo File Operation",
            "Undo File Operation",
            true,
            out,
        );
        cmd_item(ui, "File: Restore Deleted…", "Restore Deleted…", true, out);
    }

    fn menu_selection(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        let has_editor = matches!(self.tabs.get(self.active_tab), Some(Tab::Editor(_)));
        if ui
            .add_enabled(
                has_editor || crate::app::last_text_focus(ui.ctx()).is_some(),
                design::menu_entry("Select All", clip_keys(egui::Key::A), false),
            )
            .clicked()
        {
            out.push(Action::Clipboard(Clip::SelectAll));
            ui.close();
        }
        cmd_item(
            ui,
            "Selection: Expand Selection",
            "Expand Selection",
            has_editor,
            out,
        );
        cmd_item(
            ui,
            "Selection: Shrink Selection",
            "Shrink Selection",
            has_editor,
            out,
        );
        design::menu_separator(ui);
        cmd_item(
            ui,
            "Selection: Add Next Occurrence",
            "Add Next Occurrence",
            has_editor,
            out,
        );
        cmd_item(ui, "Trigger Suggest", "Trigger Suggest", has_editor, out);
    }
}
