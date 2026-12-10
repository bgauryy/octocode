//! Menu items for `View`, `Go`, `Run`, `Terminal`, `Window`, and `Help`.

use eframe::egui::Ui;

use super::{check_item, cmd_item};
use crate::app::{Action, App};
use crate::shell::overlay::OverlayKind;
use tiny_ui::{design, icons};

impl App {
    pub(super) fn menu_view(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        cmd_item(ui, "Show All Commands", "Command Palette…", true, out);
        design::menu_separator(ui);
        cmd_item(ui, "View: Show Files", "Explorer", true, out);
        cmd_item(ui, "Search: Find in Files", "Search", true, out);
        cmd_item(ui, "View: Show Source Control", "Source Control", true, out);
        cmd_item(ui, "View: Show Plugins", "Plugins", true, out);
        cmd_item(
            ui,
            "Problems: Show Errors and Warnings",
            "Problems",
            true,
            out,
        );
        design::menu_separator(ui);
        check_item(
            ui,
            self.show_sidebar,
            Some("View: Toggle Side Bar"),
            "Primary Side Bar",
            Action::ToggleSidebar,
            out,
        );
        check_item(
            ui,
            self.show_terminal,
            Some("View: Toggle Terminal"),
            "Bottom Panel",
            Action::ToggleTerminal,
            out,
        );
        check_item(
            ui,
            self.is_right_panel_open(),
            Some("View: Toggle Agent Panel"),
            "Secondary Side Bar (Agent & Panels)",
            Action::ToggleAgentPanel,
            out,
        );
        design::menu_separator(ui);
        check_item(
            ui,
            self.config.inlay_hints,
            Some("View: Toggle Inlay Hints"),
            "Inlay Hints",
            Action::ToggleInlayHints,
            out,
        );
        check_item(
            ui,
            self.config.error_lens,
            Some("View: Toggle Inline Error Lens"),
            "Inline Error Lens",
            Action::ToggleErrorLens,
            out,
        );
        design::menu_separator(ui);
        cmd_item(ui, "Preferences: Color Theme", "Color Theme…", true, out);
        cmd_item(ui, "Preferences: Larger Text", "Zoom In", true, out);
        cmd_item(ui, "Preferences: Smaller Text", "Zoom Out", true, out);
        cmd_item(ui, "Preferences: Reset Text Size", "Reset Zoom", true, out);
    }

    pub(super) fn menu_go(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        cmd_item(ui, "Go: Back", "Back", self.jump_history.can_go_back(), out);
        cmd_item(
            ui,
            "Go: Forward",
            "Forward",
            self.jump_history.can_go_forward(),
            out,
        );
        design::menu_separator(ui);
        cmd_item(
            ui,
            "Go to File…",
            "Go to File…",
            !self.workspace_spec.is_empty(),
            out,
        );
        cmd_item(ui, "File: Open Recent…", "Switch Workspace…", true, out);
        design::menu_separator(ui);
        cmd_item(ui, "Go to Definition", "Go to Definition", true, out);
        cmd_item(ui, "Go to Declaration", "Go to Declaration", true, out);
        cmd_item(
            ui,
            "Go to Type Definition",
            "Go to Type Definition",
            true,
            out,
        );
        cmd_item(
            ui,
            "Go to Implementation",
            "Go to Implementation",
            true,
            out,
        );
        cmd_item(ui, "Go to References", "Go to References", true, out);
        cmd_item(ui, "Go to Bracket", "Go to Bracket", true, out);
        design::menu_separator(ui);
        cmd_item(ui, "Go to Next Change", "Next Change", true, out);
        cmd_item(ui, "Go to Previous Change", "Previous Change", true, out);
    }

    pub(super) fn menu_run(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        cmd_item(ui, "Agent: Open", "Run Coding Agent", !self.restricted, out);
        cmd_item(
            ui,
            "Agent: Open Chat as Editor",
            "Open Chat as Editor",
            true,
            out,
        );
        design::menu_separator(ui);
        if self.config.tasks.is_empty() {
            if design::menu_item(ui, "Configure Tasks in Settings…", String::new(), true).clicked()
            {
                out.push(Action::OpenSettingsToml);
                ui.close();
            }
        } else {
            for name in self.config.tasks.keys() {
                let title = format!("Run Task: {name}");
                if design::menu_item(ui, &title, String::new(), !self.restricted).clicked() {
                    out.push(Action::RunTask(name.clone()));
                    ui.close();
                }
            }
        }
    }

    pub(super) fn menu_terminal(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        let has_ws = !self.workspace_spec.is_empty();
        cmd_item(ui, "Terminal: New Terminal", "New Terminal", has_ws, out);
        cmd_item(
            ui,
            "Terminal: Split Terminal",
            "Split Terminal",
            has_ws,
            out,
        );
        if !self.extra_roots.is_empty() {
            design::submenu(ui, "New Terminal in Folder", |ui| {
                for (path, name, restricted) in self.all_workspace_roots() {
                    if design::menu_item(ui, &name, String::new(), !restricted).clicked() {
                        out.push(Action::OpenInTerminal(path));
                        ui.close();
                    }
                }
            });
        }
        design::menu_separator(ui);
        cmd_item(
            ui,
            "Terminal: Find in Terminal",
            "Find in Terminal",
            !self.terminals.is_empty(),
            out,
        );
        cmd_item(
            ui,
            "Terminal: Clear Terminal",
            "Clear Terminal",
            !self.terminals.is_empty(),
            out,
        );
        cmd_item(
            ui,
            "Terminal: Rename Terminal…",
            "Rename Terminal…",
            !self.terminals.is_empty(),
            out,
        );
        cmd_item(
            ui,
            "Terminal: Close Terminal",
            "Kill Terminal",
            !self.terminals.is_empty(),
            out,
        );
    }

    pub(super) fn menu_window(&self, ui: &mut Ui, out: &mut Vec<Action>) {
        cmd_item(ui, "File: New Window", "New Window", true, out);
        cmd_item(ui, "File: Open Recent…", "Switch Workspace…", true, out);
        let parked = self.parked_summaries();
        if !parked.is_empty() {
            design::menu_separator(ui);
            for item in parked {
                let pill = item.status_pill();
                let label = if pill.is_empty() {
                    format!("{} {}", icons::ACTIVE_DOT, item.name)
                } else {
                    format!("{} {} ({pill})", icons::ACTIVE_DOT, item.name)
                };
                if design::menu_item(ui, &label, String::new(), true).clicked() {
                    out.push(Action::SwitchWorkspace(item.spec));
                    ui.close();
                }
            }
        }
        design::menu_separator(ui);
        cmd_item(
            ui,
            "View: Next Tab",
            "Next Editor",
            !self.tabs.is_empty(),
            out,
        );
        cmd_item(
            ui,
            "View: Previous Tab",
            "Previous Editor",
            !self.tabs.is_empty(),
            out,
        );
        cmd_item(ui, "Window: Close Window", "Close Window", true, out);
    }

    pub(super) fn menu_help(ui: &mut Ui, out: &mut Vec<Action>) {
        cmd_item(ui, "Help: Welcome", "Welcome", true, out);
        cmd_item(ui, "Show All Commands", "Show All Commands", true, out);
        #[cfg(any(test, feature = "scripted"))]
        crate::agent::design_lab::menu_item(ui);
        design::menu_separator(ui);
        cmd_item(
            ui,
            "Language Server: Restart",
            "Restart Language Server",
            true,
            out,
        );
        if ui
            .button(format!("tinyeditor {}", env!("CARGO_PKG_VERSION")))
            .clicked()
        {
            out.push(Action::Open(OverlayKind::Recent));
            ui.close();
        }
    }
}
