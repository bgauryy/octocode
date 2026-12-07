//! Top-level menu builders: `File`, `Edit`, `Selection` here; `View`..`Help` in `views_menu`.

#[path = "views_menu.rs"]
mod views_menu;

use eframe::egui::{self, Ui};
use tiny_config::RecentEntry;

use crate::app::{Action, App, Clip, Tab};
use crate::look::icons;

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
    let keys = cmd
        .keys
        .map(crate::shell::commands::Keys::label)
        .unwrap_or_default();
    if ui
        .add_enabled(enabled, egui::Button::new(label).shortcut_text(keys))
        .clicked()
    {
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
    let prefix = if checked {
        format!("{}  {label}", icons::CHECK)
    } else {
        format!("    {label}")
    };
    let keys = cmd_title
        .and_then(crate::shell::commands::find)
        .and_then(|c| c.keys)
        .map(crate::shell::commands::Keys::label)
        .unwrap_or_default();
    if ui
        .add(egui::Button::new(prefix).shortcut_text(keys))
        .clicked()
    {
        out.push(act);
        ui.close();
    }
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
        ui.separator();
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
        ui.separator();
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
        ui.separator();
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
        ui.separator();
        cmd_item(ui, "Preferences: Open Settings", "Settings…", true, out);
        ui.separator();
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
        ui.menu_button("Open Recent", |ui| {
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
                ui.separator();
                for entry in recent.iter().take(10) {
                    let prefix = if entry.pinned {
                        format!("{} {}", icons::PIN, entry.label)
                    } else {
                        entry.label.clone()
                    };
                    if ui.button(prefix).on_hover_text(&entry.subtitle).clicked() {
                        out.push(Action::SwitchWorkspace(entry.spec.clone()));
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("Clear Recently Opened").clicked() {
                    out.push(Action::ClearRecent);
                    ui.close();
                }
            }
        });
    }

    fn menu_edit(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        let has_editor = matches!(self.tabs.get(self.active_tab), Some(Tab::Editor(_)));
        cmd_item(ui, "Edit: Undo", "Undo", true, out);
        cmd_item(ui, "Edit: Redo", "Redo", true, out);
        ui.separator();
        if ui
            .add_enabled(
                has_editor,
                egui::Button::new("Cut").shortcut_text("Cmd/Ctrl+X"),
            )
            .clicked()
        {
            out.push(Action::Clipboard(Clip::Cut));
            ui.close();
        }
        if ui
            .add_enabled(
                has_editor,
                egui::Button::new("Copy").shortcut_text("Cmd/Ctrl+C"),
            )
            .clicked()
        {
            out.push(Action::Clipboard(Clip::Copy));
            ui.close();
        }
        if ui
            .add_enabled(
                has_editor,
                egui::Button::new("Paste").shortcut_text("Cmd/Ctrl+V"),
            )
            .clicked()
        {
            out.push(Action::Clipboard(Clip::Paste));
            ui.close();
        }
        ui.separator();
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
                has_editor,
                egui::Button::new("Select All").shortcut_text("Cmd/Ctrl+A"),
            )
            .clicked()
        {
            out.push(Action::Clipboard(Clip::SelectAll));
            ui.close();
        }
        cmd_item(ui, "Trigger Suggest", "Trigger Suggest", has_editor, out);
    }
}
