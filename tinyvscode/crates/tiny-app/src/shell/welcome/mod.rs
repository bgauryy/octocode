//! `Tab::Welcome`: the full-canvas Home screen shown on empty-window launch, `--welcome`,
//! `File: Close Folder`, and `Help: Welcome`.

mod widgets;

use eframe::egui::{self, RichText, Ui};
use tiny_core::config::RecentEntry;
use widgets::{welcome_card, welcome_link_row};

use crate::app::{Action, App, SideView};
use crate::shell::overlay::OverlayKind;
use tiny_ui::design;
use tiny_ui::icons;

/// Store `CHOICES` key overriding `config.startup_welcome` from the Welcome checkbox.
pub(crate) const STARTUP_WELCOME_CHOICE: &str = "startup.welcome";

impl App {
    pub(crate) fn startup_welcome_enabled(&self) -> bool {
        self.store
            .as_ref()
            .and_then(|s| s.choice(STARTUP_WELCOME_CHOICE).ok().flatten())
            .map_or(self.config.startup_welcome, |v| v != "0")
    }

    pub(crate) fn welcome_screen(&mut self, ui: &mut Ui) {
        tiny_ui::scroll::vertical()
            .id_salt("welcome-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let avail_w = ui.available_width();
                let max_w = (avail_w - 8.0 * design::UNIT).clamp(0.0, 960.0);
                let side_margin = (avail_w - max_w) * 0.5;
                ui.add_space(5.0 * design::UNIT);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(side_margin);
                    ui.vertical(|ui| {
                        ui.set_width(max_w);
                        self.draw_welcome_header(ui);
                        self.draw_welcome_plan(ui, max_w);
                        ui.add_space(6.0 * design::UNIT);
                        if max_w >= 720.0 {
                            let col_w = (max_w - 6.0 * design::UNIT) * 0.5;
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                ui.vertical(|ui| {
                                    ui.set_width(col_w);
                                    self.draw_welcome_left(ui, col_w);
                                });
                                ui.add_space(6.0 * design::UNIT);
                                ui.vertical(|ui| {
                                    ui.set_width(col_w);
                                    self.draw_welcome_right(ui, col_w);
                                });
                            });
                        } else {
                            self.draw_welcome_left(ui, max_w);
                            ui.add_space(5.0 * design::UNIT);
                            self.draw_welcome_right(ui, max_w);
                        }
                        ui.add_space(6.0 * design::UNIT);
                        self.draw_welcome_footer(ui);
                        ui.add_space(4.0 * design::UNIT);
                    });
                });
            });
    }

    fn draw_welcome_plan(&mut self, ui: &mut Ui, width: f32) {
        use crate::agent::ChatEntry;
        use tiny_core::agent::acp::PlanStatus;
        let Some(entries) = self.agent.acp.entries.iter().rev().find_map(|entry| {
            if let ChatEntry::Plan { entries, .. } = entry {
                Some(entries)
            } else {
                None
            }
        }) else {
            return;
        };
        if entries.is_empty() {
            return;
        }
        let completed = entries
            .iter()
            .filter(|entry| entry.status == PlanStatus::Completed)
            .count();
        let next = entries
            .iter()
            .find(|entry| entry.status != PlanStatus::Completed);
        let detail = next.map_or_else(
            || "All steps completed".into(),
            |entry| {
                entry.shared_status.as_ref().map_or_else(
                    || entry.content.clone(),
                    |status| format!("{} · {status}", entry.content),
                )
            },
        );
        ui.add_space(3.0 * design::UNIT);
        if welcome_card(
            ui,
            width,
            &format!("Chat plan {completed}/{}", entries.len()),
            &detail,
            self.theme.panel,
            self.theme.accent,
        ) {
            self.actions.push(Action::OpenAgent);
        }
    }

    fn draw_welcome_header(&self, ui: &mut Ui) {
        ui.label(
            RichText::new("tinyeditor")
                .size(design::HERO + 4.0)
                .color(self.theme.text)
                .strong(),
        );
        ui.add_space(design::UNIT * 0.5);
        ui.label(
            RichText::new("Code, Git, persistent shells and coding agents — in one native window")
                .size(design::TEXT)
                .color(self.theme.weak_text),
        );
    }

    fn draw_welcome_left(&mut self, ui: &mut Ui, width: f32) {
        crate::shell::panels::heading(ui, "Start");
        ui.add_space(design::UNIT);
        let start_items: &[(&str, &str, &str, Action)] = &[
            (
                icons::NEW,
                "New File…",
                "File: New File…",
                Action::OnActive(crate::app::OnActive::NewFile),
            ),
            (
                icons::OPEN,
                "Open File or Folder…",
                "File: Open…",
                Action::PromptOpenFileOrFolder,
            ),
            (
                icons::FOLDER_OPEN,
                "Open Folder…",
                "File: Open Folder…",
                Action::PromptOpenFolder,
            ),
            (
                icons::WORKSPACE,
                "Open Workspace from File…",
                "File: Open Workspace from File…",
                Action::PromptOpenWorkspaceFile,
            ),
            (
                icons::PLUGINS,
                "Open Coding Agent",
                "Agent: Open",
                Action::OpenAgent,
            ),
        ];
        for (icon, label, cmd_title, act) in start_items {
            if welcome_link_row(ui, width, icon, label, cmd_title, self.theme.link) {
                self.actions.push(act.clone());
            }
        }

        ui.add_space(5.0 * design::UNIT);
        let recent: Vec<RecentEntry> = self
            .store
            .as_ref()
            .and_then(|s| s.recent_entries().ok())
            .unwrap_or_default();
        ui.horizontal(|ui| {
            crate::shell::panels::heading(ui, "Recent");
            if recent.iter().any(|r| !r.pinned) {
                ui.add_space(2.0 * design::UNIT);
                let clear_btn = egui::Button::new(
                    RichText::new("Clear")
                        .size(design::SMALL)
                        .color(self.theme.weak_text),
                )
                .frame(false);
                if ui
                    .add(clear_btn)
                    .on_hover_text("Clear unpinned recent items")
                    .clicked()
                {
                    self.actions.push(Action::ClearRecent);
                }
            }
        });
        ui.add_space(design::UNIT);
        if recent.is_empty() {
            ui.label(
                RichText::new("Folders and .code-workspace files you open appear here.")
                    .size(design::SMALL)
                    .color(self.theme.weak_text),
            );
            return;
        }
        for entry in recent.iter().take(8) {
            self.draw_welcome_recent_row(ui, width, entry);
        }
        if recent.len() > 8
            && welcome_link_row(
                ui,
                width,
                icons::MORE,
                "More Recent Workspaces…",
                "File: Open Recent…",
                self.theme.link,
            )
        {
            self.actions.push(Action::Open(OverlayKind::Recent));
        }
    }

    fn draw_welcome_right(&mut self, ui: &mut Ui, width: f32) {
        self.draw_welcome_background_card(ui, width);
        crate::shell::panels::heading(ui, "Get Started");
        ui.add_space(design::UNIT);
        let theme_desc = format!(
            "Current theme: {} — preview or import VS Code themes",
            self.theme.name
        );
        // The shortcut as this platform and the user's keymap write it.
        let switch_keys = crate::shell::commands::find("File: Open Recent…")
            .map(|command| crate::shell::commands::Keymap::label_in(ui.ctx(), command))
            .unwrap_or_default();
        let switch_desc = format!(
            "Switch workspaces with {switch_keys} while dev servers & agents keep running."
        );
        let cards: &[(&str, &str, Action)] = &[
            (
                "Choose Color Theme",
                &theme_desc,
                Action::Open(OverlayKind::Themes),
            ),
            (
                "Multi-Project in One Window",
                &switch_desc,
                Action::Open(OverlayKind::Recent),
            ),
            (
                "Plugins & Language Servers",
                "Browse signed WASM extensions and one-click language servers.",
                Action::ShowView(SideView::Plugins),
            ),
            (
                "Configure tinyeditor",
                "Edit config.toml for tasks, keybindings, warm LSP slots, and agent protocol.",
                Action::OpenSettings,
            ),
        ];
        for (title, desc, act) in cards {
            if welcome_card(ui, width, title, desc, self.theme.panel, self.theme.accent) {
                self.actions.push(act.clone());
            }
            ui.add_space(1.5 * design::UNIT);
        }
    }

    fn draw_welcome_footer(&mut self, ui: &mut Ui) {
        ui.separator();
        ui.add_space(design::UNIT);
        let mut show_on_startup = self.startup_welcome_enabled();
        ui.horizontal(|ui| {
            if ui
                .checkbox(
                    &mut show_on_startup,
                    "Show welcome page when opening an empty window",
                )
                .changed()
                && let Some(store) = self.store.clone()
            {
                let value = if show_on_startup { "1" } else { "0" };
                self.spawn(move || {
                    crate::app::Msg::Quiet(store.set_choice(STARTUP_WELCOME_CHOICE, Some(value)))
                });
            }
        });
    }
}
