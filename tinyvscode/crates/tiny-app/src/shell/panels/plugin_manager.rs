//! Extension Manager (`SideView::Plugins`): multi-source installer bar, permission/escalation
//! consent cards & pre-install modal, `icon.png` plugin cards, settings/enable/reload/uninstall controls.

use eframe::egui::{self, Align, Context, Key, Layout, RichText, Sense, Ui, Vec2};
use tiny_core::plugin::Placement;

use super::dialogs::ask;
use super::note;
use crate::app::{Action, App};
use tiny_ui::design;

impl App {
    /// Draws the Extension Manager inside `SideView::Plugins` plus any `Placement::Side` views.
    pub(super) fn plugins_view(&mut self, ui: &mut Ui) {
        let mut actions = Vec::new();
        self.draw_plugin_guardrails(ui, &mut actions);
        design::padded(ui, |ui| self.draw_install_bar(ui, &mut actions));
        ui.add_space(design::UNIT);

        if self.plugins.is_empty() {
            design::padded(ui, |ui| {
                ui.label(RichText::new("No plugins installed").color(self.theme.text));
                note(
                    ui,
                    "Install by catalog id, `github:owner/repo`, or local folder path above — or drop \
                     a plugin folder into ~/.tinyeditor/plugins.",
                );
            });
            self.actions.extend(actions);
            return;
        }

        let ctx = ui.ctx().clone();
        for p in &mut self.plugins {
            let _ = p.icon_texture(&ctx);
        }

        tiny_ui::scroll::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                design::padded(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for index in 0..self.plugins.len() {
                        if index > 0 {
                            // A soft line between two plugins, with the same room on both sides.
                            ui.add_space(2.5 * design::UNIT);
                            let (line, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 1.0),
                                Sense::hover(),
                            );
                            ui.painter().hline(
                                line.x_range(),
                                line.center().y,
                                design::soft_line(ui),
                            );
                        }
                        ui.add_space(2.5 * design::UNIT);
                        self.draw_plugin_card(ui, index, &mut actions);
                    }
                    ui.add_space(2.5 * design::UNIT);
                });
                if self.plugins.iter().any(|p| p.has_views(Placement::Side)) {
                    ui.add_space(design::UNIT);
                    design::tight(ui, |ui| {
                        self.plugin_views(ui, Placement::Side, &mut actions);
                    });
                }
            });
        self.actions.extend(actions);
    }

    fn draw_install_bar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        ui.spacing_mut().item_spacing.y = 1.5 * design::UNIT;
        let can_install = !self.plugin_installing && !self.plugin_install_input.trim().is_empty();
        let label = if self.plugin_installing {
            "Staging…"
        } else {
            "Install"
        };
        // The field and its button share a row: the button at the right, the field the rest.
        let (clicked, enter) = ui
            .allocate_ui_with_layout(
                Vec2::new(ui.available_width(), design::BUTTON),
                Layout::right_to_left(Align::Center),
                |ui| {
                    let clicked = ui
                        .add_enabled(
                            can_install,
                            egui::Button::new(label).min_size(Vec2::new(0.0, design::BUTTON)),
                        )
                        .clicked();
                    let field = ui.add_enabled(
                        !self.plugin_installing,
                        egui::TextEdit::singleline(&mut self.plugin_install_input)
                            .hint_text("Catalog id, github:owner/repo, or a folder")
                            .desired_width(f32::INFINITY),
                    );
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    (clicked, enter)
                },
            )
            .inner;
        ui.checkbox(
            &mut self.plugin_install_dev,
            RichText::new("Link the folder (development)").size(design::SMALL),
        )
        .on_hover_text("Use the plugin from its folder, without copying it");
        if (clicked || enter) && can_install {
            actions.push(Action::PluginInstall {
                source: self.plugin_install_input.trim().to_owned(),
                dev_link: self.plugin_install_dev,
            });
        }
    }

    /// Pre-install permission & signature consent modal (`self.pending_plugin_install`).
    pub(super) fn plugin_consent_dialog(&mut self, ctx: &Context) {
        let Some(staged) = &self.pending_plugin_install else {
            return;
        };
        let title = format!(
            "Install “{}” v{}?",
            staged.manifest.name, staged.manifest.version
        );
        let trust_badge = staged.trust.badge_label();
        let perms: Vec<String> = staged
            .manifest
            .permissions
            .iter()
            .map(|p| format!("• {} — {}", p.name(), describe_permission(p.name())))
            .collect();
        let hosts = staged.manifest.host_permissions.clone();
        let summary = staged.contribution_summary();
        let desc = staged.manifest.description.clone();

        let answer = ask(
            ctx,
            &self.theme,
            &title,
            &["Approve & Install", "Cancel"],
            |ui| {
                if !desc.is_empty() {
                    ui.label(desc.as_str());
                }
                ui.label(
                    RichText::new(format!("Publisher trust: {trust_badge}"))
                        .size(design::SMALL)
                        .color(self.theme.weak_text),
                );
                if !perms.is_empty() {
                    ui.label(RichText::new("Requested permissions:").strong());
                    for line in &perms {
                        ui.label(RichText::new(line).size(design::SMALL));
                    }
                }
                if !hosts.is_empty() {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("Outbound network hosts: {}", hosts.join(", ")),
                    );
                }
                if !summary.is_empty() {
                    ui.label(
                        RichText::new(format!("Contributes: {}", summary.join(" · ")))
                            .size(design::SMALL)
                            .color(self.theme.weak_text),
                    );
                }
            },
        );
        if let Some(button) = answer
            && let Some(staged) = self.pending_plugin_install.take()
        {
            self.commit_staged_plugin(staged, button == 0);
        }
    }
}

fn describe_permission(name: &str) -> &'static str {
    match name {
        "read:workspace" => "Read workspace files, open editor text, and git status",
        "write:editor" => "Apply revision-checked edits and open files",
        "diagnostics" => "Publish inline warnings and errors in editors",
        "storage" => "Store up to 1 MiB in plugin key-value state",
        "ui" => "Show notifications, panels, and sandboxed local HTML forms",
        "events" => "Receive file, editor, and git change events",
        "net:http" => "Make HTTP/HTTPS calls to approved host_permissions",
        "agent" => "Expose tools and context to coding agents over MCP",
        "terminal" => "Propose shell commands (always asks before running)",
        _ => "Legacy plugin capability",
    }
}
