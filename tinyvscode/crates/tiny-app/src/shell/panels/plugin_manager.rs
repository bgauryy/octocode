//! Extension Manager (`SideView::Plugins`): multi-source installer bar, permission/escalation
//! consent cards & pre-install modal, `icon.png` plugin cards, settings/enable/reload/uninstall controls.

use eframe::egui::{
    self, Align, Color32, Context, CornerRadius, Frame, Key, Layout, Margin, Popup, RichText,
    ScrollArea, Sense, Stroke, Ui, Vec2,
};
use tiny_plugin::{BadgeTone, Placement};

use super::dialogs::ask;
use super::note;
use super::plugin_widgets::draw_badge_pill;
use crate::app::{Action, App};
use crate::host::triggers::PluginRuntimeState;
use crate::look::design::{self, IconButton};
use crate::look::icons;
use crate::look::theme::mix;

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

        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            design::padded(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.5 * design::UNIT;
                for index in 0..self.plugins.len() {
                    self.draw_plugin_card(ui, index, &mut actions);
                }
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
        ui.spacing_mut().item_spacing.y = design::UNIT;
        let resp = ui.add_enabled(
            !self.plugin_installing,
            egui::TextEdit::singleline(&mut self.plugin_install_input)
                .hint_text("Install: id, github:owner/repo, or path…")
                .desired_width(f32::INFINITY),
        );
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.plugin_install_dev, "Dev link");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let can_install =
                    !self.plugin_installing && !self.plugin_install_input.trim().is_empty();
                let label = if self.plugin_installing {
                    "Staging…"
                } else {
                    "Install"
                };
                if (ui
                    .add_enabled(can_install, egui::Button::new(label))
                    .clicked()
                    || enter)
                    && can_install
                {
                    actions.push(Action::PluginInstall {
                        source: self.plugin_install_input.trim().to_owned(),
                        dev_link: self.plugin_install_dev,
                    });
                }
            });
        });
    }

    #[expect(
        clippy::too_many_lines,
        reason = "renders one cohesive Extension Manager card: icon, badges, consent banner, and action bar"
    )]
    fn draw_plugin_card(&self, ui: &mut Ui, index: usize, actions: &mut Vec<Action>) {
        let plugin = &self.plugins[index];
        let border = if matches!(plugin.state, PluginRuntimeState::NeedsApproval { .. }) {
            mix(self.theme.panel, ui.visuals().warn_fg_color, 0.55)
        } else {
            design::line_color(ui)
        };
        Frame::NONE
            .fill(mix(self.theme.panel, self.theme.background, 0.35))
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(design::RADIUS))
            .inner_margin(Margin::same(design::PAD))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = design::UNIT;
                ui.horizontal(|ui| {
                    draw_card_icon(ui, plugin, &self.theme);
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(plugin.name()).color(self.theme.text).strong());
                            ui.label(
                                RichText::new(format!("v{}", plugin.manifest.version))
                                    .size(design::SMALL)
                                    .color(self.theme.weak_text),
                            );
                            let trust_tone = match plugin.trust {
                                tiny_plugin::sig::TrustTier::VerifiedOfficial { .. } => {
                                    BadgeTone::Ok
                                }
                                tiny_plugin::sig::TrustTier::VerifiedAuthor { .. } => {
                                    BadgeTone::Info
                                }
                                tiny_plugin::sig::TrustTier::UnsignedLocalDev => BadgeTone::Neutral,
                            };
                            draw_badge_pill(
                                ui,
                                &plugin.trust.badge_label(),
                                trust_tone,
                                &self.theme,
                            );
                        });
                        let (state_label, state_tone) = match &plugin.state {
                            PluginRuntimeState::Active => ("Active", BadgeTone::Ok),
                            PluginRuntimeState::PendingTrigger => {
                                ("Lazy (idle)", BadgeTone::Neutral)
                            }
                            PluginRuntimeState::Disabled => ("Disabled", BadgeTone::Neutral),
                            PluginRuntimeState::NeedsApproval { .. } => {
                                ("Needs approval", BadgeTone::Warn)
                            }
                            PluginRuntimeState::Faulted(_) => ("Faulted", BadgeTone::Error),
                        };
                        draw_badge_pill(ui, state_label, state_tone, &self.theme);
                    });
                });

                if !plugin.manifest.description.is_empty() {
                    note(ui, &plugin.manifest.description);
                }
                if !plugin.data.is_empty() {
                    note(ui, &plugin.data);
                }
                if let PluginRuntimeState::Faulted(err) = &plugin.state {
                    ui.colored_label(ui.visuals().error_fg_color, err);
                }

                if let PluginRuntimeState::NeedsApproval { reasons } = &plugin.state {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("Capabilities require approval: {}", reasons.join(", ")),
                    );
                    ui.horizontal(|ui| {
                        if design::primary_button(
                            ui,
                            "Approve & Enable",
                            self.theme.on_accent(),
                            0.0,
                        )
                        .clicked()
                        {
                            actions.push(Action::PluginSetEnabled {
                                plugin_id: plugin.id.clone(),
                                enabled: true,
                            });
                        }
                        if design::button(ui, "Uninstall").clicked() {
                            actions.push(Action::PluginUninstall {
                                plugin_id: plugin.id.clone(),
                                purge_data: true,
                            });
                        }
                    });
                    return;
                }

                ui.horizontal(|ui| {
                    let toggle_label = if plugin.is_enabled() {
                        "Disable"
                    } else {
                        "Enable"
                    };
                    if ui.small_button(toggle_label).clicked() {
                        actions.push(Action::PluginSetEnabled {
                            plugin_id: plugin.id.clone(),
                            enabled: !plugin.is_enabled(),
                        });
                    }
                    if plugin.form_path().is_some()
                        && ui
                            .small_button("Settings")
                            .on_hover_text("Open plugin settings page")
                            .clicked()
                    {
                        actions.push(Action::PluginOpenForm {
                            plugin_id: plugin.id.clone(),
                            form: None,
                        });
                    }
                    if ui.small_button("Reload").clicked() {
                        actions.push(Action::PluginReload(plugin.id.clone()));
                    }
                    let more = ui.add(IconButton::new(icons::MORE, "Plugin actions"));
                    Popup::menu(&more).show(|ui| {
                        ui.set_min_width(design::MENU_WIDTH);
                        for cmd in plugin.commands() {
                            if design::menu_item(ui, &cmd.title, String::new(), true).clicked() {
                                actions.push(Action::RunPlugin {
                                    plugin: index,
                                    command: cmd.id.clone(),
                                    title: format!("{}: {}", plugin.name(), cmd.title),
                                });
                            }
                        }
                        if !plugin.commands().is_empty() {
                            design::menu_separator(ui);
                        }
                        if design::menu_item(ui, "Uninstall", String::new(), true).clicked() {
                            actions.push(Action::PluginUninstall {
                                plugin_id: plugin.id.clone(),
                                purge_data: false,
                            });
                        }
                        if design::menu_item(ui, "Uninstall & Purge Data", String::new(), true)
                            .clicked()
                        {
                            actions.push(Action::PluginUninstall {
                                plugin_id: plugin.id.clone(),
                                purge_data: true,
                            });
                        }
                    });
                });
            });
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

fn draw_card_icon(
    ui: &mut Ui,
    plugin: &crate::app::LoadedPlugin,
    theme: &crate::look::theme::Theme,
) {
    let size = Vec2::splat(24.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if let Some(tex) = plugin.cached_icon() {
        ui.painter().image(
            tex.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        return;
    }
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(design::RADIUS),
        mix(theme.panel, theme.accent, 0.22),
    );
    let monogram: String = plugin
        .manifest
        .icon
        .as_deref()
        .filter(|g| {
            !g.is_empty()
                && !std::path::Path::new(g)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        })
        .map_or_else(
            || {
                plugin
                    .name()
                    .chars()
                    .find(|c| c.is_alphanumeric())
                    .map_or_else(|| "P".to_owned(), |c| c.to_uppercase().to_string())
            },
            ToOwned::to_owned,
        );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        monogram,
        egui::FontId::proportional(design::TEXT),
        theme.accent,
    );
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
