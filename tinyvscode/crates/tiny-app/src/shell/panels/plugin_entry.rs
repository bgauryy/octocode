//! One plugin in the Extension Manager's list: icon, name, state, description, signer and
//! actions.

use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Popup, RichText, Sense, Ui, Vec2};

use super::note;
use crate::app::{Action, App};
use crate::host::triggers::PluginRuntimeState;
use tiny_ui::design::{self, IconButton};
use tiny_ui::icons;
use tiny_ui::theme::mix;

impl App {
    /// One plugin of the list: its icon, name and version with its state at the right, what
    /// it does, who signed it, and its actions. Entries are parted by a soft line, not boxed,
    /// so they are all as wide as the view.
    pub(super) fn draw_plugin_card(&self, ui: &mut Ui, index: usize, actions: &mut Vec<Action>) {
        let plugin = &self.plugins[index];
        let weak = self.theme.weak_text;
        let small =
            |text: String, color: Color32| RichText::new(text).size(design::SMALL).color(color);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0 * design::UNIT;
            draw_card_icon(ui, plugin, &self.theme);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = design::UNIT;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.5 * design::UNIT;
                    ui.label(RichText::new(plugin.name()).color(self.theme.text).strong());
                    ui.label(small(format!("v{}", plugin.manifest.version), weak));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (state, color) = self.plugin_state_label(ui, plugin);
                        ui.label(small(format!("{} {state}", icons::ACTIVE_DOT), color));
                    });
                });
                if !plugin.manifest.description.is_empty() {
                    note(ui, &plugin.manifest.description);
                }
                if !plugin.data.is_empty() {
                    note(ui, &plugin.data);
                }
                let (trust, signer) = match &plugin.trust {
                    tiny_core::plugin::sig::TrustTier::VerifiedOfficial { .. } => {
                        ("Official".to_owned(), String::new())
                    }
                    tiny_core::plugin::sig::TrustTier::VerifiedAuthor { fingerprint, .. } => {
                        let short: String = fingerprint.chars().take(8).collect();
                        (
                            format!("Signed · {short}"),
                            format!("Signer key {fingerprint}"),
                        )
                    }
                    tiny_core::plugin::sig::TrustTier::UnsignedLocalDev => (
                        "Unsigned".to_owned(),
                        "No signature: installed from a local folder".to_owned(),
                    ),
                };
                let trust = ui.label(small(trust, weak));
                if !signer.is_empty() {
                    trust.on_hover_text(signer);
                }
                if let PluginRuntimeState::Faulted(err) = &plugin.state {
                    ui.label(small(err.clone(), ui.visuals().error_fg_color));
                }
                ui.add_space(0.5 * design::UNIT);
                self.plugin_entry_actions(ui, index, actions);
            });
        });
    }

    /// The state of a plugin in a word, and the color that says how it is doing.
    fn plugin_state_label(
        &self,
        ui: &Ui,
        plugin: &crate::app::LoadedPlugin,
    ) -> (&'static str, Color32) {
        let fill = self.theme.panel;
        match &plugin.state {
            PluginRuntimeState::Active => ("Active", self.theme.text_on(self.theme.added, fill)),
            PluginRuntimeState::PendingTrigger => ("Idle", self.theme.weak_text),
            PluginRuntimeState::Disabled => ("Disabled", self.theme.weak_text),
            PluginRuntimeState::NeedsApproval { .. } => {
                ("Needs approval", ui.visuals().warn_fg_color)
            }
            PluginRuntimeState::Faulted(_) => ("Faulted", ui.visuals().error_fg_color),
        }
    }

    /// The buttons of a plugin: approve it when it asks for more, otherwise turn it off,
    /// open its settings, reload it, and the rest in a menu.
    fn plugin_entry_actions(&self, ui: &mut Ui, index: usize, actions: &mut Vec<Action>) {
        let plugin = &self.plugins[index];
        // Compact buttons, all one height.
        let compact = |ui: &mut Ui, text: &str| {
            let text = RichText::new(text).size(design::SMALL);
            ui.add(egui::Button::new(text).min_size(Vec2::new(0.0, design::ROW)))
        };
        if let PluginRuntimeState::NeedsApproval { reasons } = &plugin.state {
            ui.label(
                RichText::new(format!("Asks for: {}", reasons.join(", ")))
                    .size(design::SMALL)
                    .color(ui.visuals().warn_fg_color),
            );
            ui.horizontal(|ui| {
                if design::primary_button(ui, "Approve & Enable", self.theme.on_accent(), 0.0)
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
            ui.spacing_mut().item_spacing.x = 1.5 * design::UNIT;
            let toggle = if plugin.is_enabled() {
                "Disable"
            } else {
                "Enable"
            };
            if compact(ui, toggle).clicked() {
                actions.push(Action::PluginSetEnabled {
                    plugin_id: plugin.id.clone(),
                    enabled: !plugin.is_enabled(),
                });
            }
            if plugin.form_path().is_some()
                && compact(ui, "Settings")
                    .on_hover_text("Open plugin settings page")
                    .clicked()
            {
                actions.push(Action::PluginOpenForm {
                    plugin_id: plugin.id.clone(),
                    form: None,
                });
            }
            if compact(ui, "Reload").clicked() {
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
                if design::menu_item(ui, "Uninstall & Purge Data", String::new(), true).clicked() {
                    actions.push(Action::PluginUninstall {
                        plugin_id: plugin.id.clone(),
                        purge_data: true,
                    });
                }
            });
        });
    }
}

fn draw_card_icon(ui: &mut Ui, plugin: &crate::app::LoadedPlugin, theme: &tiny_ui::theme::Theme) {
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
