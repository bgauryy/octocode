//! Plugin panels: left activity-rail plugin icons & side views (`Placement::Rail`),
//! selectable tabbed right/bottom panels (`Placement::Right`, `Placement::Bottom`),
//! and legacy `Placement::Side` sections.

use eframe::egui::{
    self, Align, Align2, Color32, FontId, Layout, Popup, RichText, ScrollArea, Sense, Ui,
    UiBuilder, Vec2,
};
use tiny_plugin::Placement;

use super::plugin_widgets::{ViewCtx, render_legacy_items, render_view_nodes};
use super::{heading, note};
use crate::app::{Action, App};
use crate::look::design::{self, IconButton};
use crate::look::icons;

/// A section title above a plugin's commands or a view.
fn section(ui: &mut Ui, title: &str) {
    ui.add_space(design::UNIT);
    design::padded(ui, |ui| heading(ui, title));
    ui.add_space(design::UNIT);
}

impl App {
    /// Draws activity-rail icons (`Placement::Rail`) below the 4 built-in `SideView` buttons.
    pub(super) fn plugin_rail_items(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let mut rail_entries = Vec::new();
        for p in &mut self.plugins {
            if !p.is_enabled() {
                continue;
            }
            let _ = p.icon_texture(&ctx);
            if let Some(decl) = p
                .manifest
                .views
                .iter()
                .find(|v| v.placement == Placement::Rail)
            {
                rail_entries.push((
                    p.id.clone(),
                    decl.id.clone(),
                    if decl.title.is_empty() {
                        p.name().to_owned()
                    } else {
                        decl.title.clone()
                    },
                    decl.icon.clone(),
                    p.cached_icon().map(egui::TextureHandle::id),
                ));
            }
        }
        for (plugin_id, view_id, title, glyph, tex_id) in rail_entries {
            let active = self.show_sidebar
                && self
                    .active_rail_plugin
                    .as_ref()
                    .is_some_and(|(pid, vid)| pid == &plugin_id && vid == &view_id);
            let (rect, response) =
                ui.allocate_exact_size(Vec2::splat(design::RAIL), Sense::click());
            let color = if active || response.hovered() {
                self.theme.text
            } else {
                self.theme.weak_text
            };
            if active {
                ui.painter().rect_filled(
                    rect.shrink(1.5 * design::UNIT),
                    egui::CornerRadius::same(design::RADIUS_LARGE),
                    design::chosen_fill(ui),
                );
            }
            if let Some(tex) = tex_id {
                let icon_rect = egui::Rect::from_center_size(rect.center(), Vec2::splat(20.0));
                ui.painter().image(
                    tex,
                    icon_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                let label = glyph
                    .filter(|g| {
                        !g.is_empty()
                            && !std::path::Path::new(g)
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                    })
                    .unwrap_or_else(|| {
                        title
                            .chars()
                            .next()
                            .map_or_else(|| "P".to_owned(), |c| c.to_uppercase().to_string())
                    });
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(design::RAIL_ICON * 0.8),
                    color,
                );
            }
            if response.on_hover_text(&title).clicked() {
                if active {
                    self.show_sidebar = false;
                } else {
                    self.actions
                        .push(Action::PluginShowView { plugin_id, view_id });
                }
            }
        }
    }

    /// Draws an active `Placement::Rail` plugin view inside the left side panel.
    pub(super) fn plugin_rail_panel(&mut self, ui: &mut Ui, plugin_id: &str, view_id: &str) {
        let Some(index) = self.plugins.iter().position(|p| p.id == plugin_id) else {
            self.active_rail_plugin = None;
            return;
        };
        let title = self.plugins[index]
            .views
            .iter()
            .find(|v| v.id == view_id)
            .map_or_else(
                || self.plugins[index].name().to_owned(),
                |v| {
                    if v.title.is_empty() {
                        self.plugins[index].name().to_owned()
                    } else {
                        v.title.clone()
                    }
                },
            );
        let has_form = self.plugins[index].form_path().is_some();
        let mut actions = Vec::new();
        design::title_bar(ui, &title, |ui| {
            if has_form
                && ui
                    .add(IconButton::new(icons::MORE, "Plugin settings"))
                    .clicked()
            {
                actions.push(Action::PluginOpenForm {
                    plugin_id: plugin_id.to_owned(),
                    form: None,
                });
            }
            if ui
                .add(IconButton::new(icons::RELOAD, "Refresh view"))
                .clicked()
            {
                self.refresh_plugin_view_by_id(plugin_id, view_id);
            }
        });
        ScrollArea::vertical()
            .id_salt(("plugin-rail-scroll", plugin_id, view_id))
            .auto_shrink(false)
            .show(ui, |ui| {
                self.render_single_plugin_view(ui, index, view_id, &mut actions);
            });
        self.actions.extend(actions);
    }

    /// Right or bottom plugin container with selectable view tabs, `⋯` panel menu, and close button.
    pub(super) fn plugin_panel(&mut self, ui: &mut Ui, placement: Placement) {
        let tabs: Vec<(usize, String, String, String)> = self
            .plugins
            .iter()
            .enumerate()
            .filter(|(_, p)| p.is_enabled())
            .flat_map(|(p_idx, p)| {
                p.views
                    .iter()
                    .filter(move |v| v.placement == placement)
                    .map(move |v| {
                        let label = if v.title.is_empty() {
                            p.name().to_owned()
                        } else {
                            v.title.clone()
                        };
                        (p_idx, p.id.clone(), v.id.clone(), label)
                    })
            })
            .collect();
        if tabs.is_empty() {
            return;
        }
        let current = match placement {
            Placement::Right => &mut self.selected_right_view,
            _ => &mut self.selected_bottom_view,
        };
        let active_idx = current
            .as_ref()
            .and_then(|(pid, vid)| tabs.iter().position(|(_, p, v, _)| p == pid && v == vid))
            .unwrap_or(0);
        let (chosen_idx, chosen_plugin, chosen_view, _) = tabs[active_idx].clone();

        let mut actions = Vec::new();
        let bar_rect = ui
            .allocate_exact_size(Vec2::new(ui.available_width(), design::TAB), Sense::hover())
            .0;
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(bar_rect.shrink2(Vec2::new(design::UNIT * 1.5, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                for (t_idx, (t_p_idx, plugin_key, view_key, label)) in tabs.iter().enumerate() {
                    let selected = t_idx == active_idx;
                    let fg = if selected {
                        self.theme.text
                    } else {
                        self.theme.weak_text
                    };
                    let text = RichText::new(label.as_str()).size(design::SMALL).color(fg);
                    let tab_resp = ui.selectable_label(selected, text);
                    let menu_key = crate::shell::menu::key::plugin_panel(*t_p_idx, view_key);
                    let menu_p = *t_p_idx;
                    crate::shell::menu::attach_row(ui, &tab_resp, menu_key, move || {
                        crate::shell::menu::Target::PluginPanel { plugin: menu_p }
                    });
                    if tab_resp.clicked() {
                        let pair = Some((plugin_key.clone(), view_key.clone()));
                        match placement {
                            Placement::Right => self.selected_right_view = pair,
                            _ => self.selected_bottom_view = pair,
                        }
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let hide = "Hide panel; opening Plugins shows it again";
                    if ui.add(IconButton::new(icons::CLOSE, hide)).clicked() {
                        match placement {
                            Placement::Right => self.show_plugin_right = false,
                            _ => self.show_plugin_bottom = false,
                        }
                    }
                    let more = ui.add(IconButton::new(icons::MORE, "Panel actions"));
                    Popup::menu(&more).show(|ui| {
                        self.draw_panel_more_menu(
                            ui,
                            chosen_idx,
                            &chosen_plugin,
                            &chosen_view,
                            &mut actions,
                        );
                    });
                });
            },
        );

        ScrollArea::vertical()
            .id_salt((
                "plugin-panel",
                placement.name(),
                &chosen_plugin,
                &chosen_view,
            ))
            .auto_shrink(false)
            .show(ui, |ui| {
                design::tight(ui, |ui| {
                    self.render_single_plugin_view(ui, chosen_idx, &chosen_view, &mut actions);
                });
            });
        self.actions.extend(actions);
    }

    pub(super) fn render_single_plugin_view(
        &self,
        ui: &mut Ui,
        plugin_idx: usize,
        view_id: &str,
        actions: &mut Vec<Action>,
    ) {
        let plugin = &self.plugins[plugin_idx];
        let view_idx = plugin
            .views
            .iter()
            .position(|v| v.id == view_id)
            .unwrap_or(0);
        let run = |command: &str| {
            let title = plugin
                .commands()
                .iter()
                .find(|known| known.id == command)
                .map_or(command, |known| known.title.as_str());
            Action::RunPlugin {
                plugin: plugin_idx,
                command: command.to_owned(),
                title: format!("{}: {title}", plugin.name()),
            }
        };
        if plugin.is_v1() {
            match plugin.view_nodes.get(view_id) {
                None => design::padded(ui, |ui| note(ui, "Loading…")),
                Some(nodes) => render_view_nodes(
                    ui,
                    &ViewCtx {
                        plugin_id: &plugin.id,
                        view_id,
                        plugin_idx,
                        view_idx,
                    },
                    nodes,
                    &self.theme,
                    &run,
                    actions,
                ),
            }
        } else {
            let colors = (self.theme.text, self.theme.weak_text);
            match plugin.content.get(view_id) {
                None => design::padded(ui, |ui| note(ui, "Loading…")),
                Some(items) if items.is_empty() => {
                    design::padded(ui, |ui| note(ui, "Nothing to show."));
                }
                Some(items) => {
                    render_legacy_items(ui, items, (plugin_idx, view_idx), colors, &run, actions);
                }
            }
        }
    }

    /// Renders `Placement::Side` views inside `SideView::Plugins`.
    pub(super) fn plugin_views(
        &self,
        ui: &mut Ui,
        placement: Placement,
        actions: &mut Vec<Action>,
    ) {
        for (index, plugin) in self.plugins.iter().enumerate() {
            if !plugin.has_views(placement) {
                continue;
            }
            for view in &plugin.views {
                if view.placement != placement {
                    continue;
                }
                let title = if view.title.is_empty() {
                    plugin.name()
                } else {
                    &view.title
                };
                section(ui, title);
                self.render_single_plugin_view(ui, index, &view.id, actions);
            }
            ui.add_space(design::UNIT);
        }
    }

    pub(super) fn draw_panel_more_menu(
        &mut self,
        ui: &mut Ui,
        chosen_idx: usize,
        chosen_plugin: &str,
        chosen_view: &str,
        actions: &mut Vec<Action>,
    ) {
        ui.set_min_width(design::MENU_WIDTH);
        if design::menu_item(ui, "Refresh View", String::new(), true).clicked() {
            self.refresh_plugin_view_by_id(chosen_plugin, chosen_view);
        }
        if self.plugins[chosen_idx].form_path().is_some()
            && design::menu_item(ui, "Plugin Settings…", String::new(), true).clicked()
        {
            actions.push(Action::PluginOpenForm {
                plugin_id: chosen_plugin.to_owned(),
                form: None,
            });
        }
        let panel_menus: Vec<(String, String)> = self.plugins[chosen_idx]
            .active_menus()
            .iter()
            .filter(|m| m.place == tiny_plugin::MenuPlace::Panel)
            .filter_map(|m| {
                let cmd = self.plugins[chosen_idx]
                    .commands()
                    .iter()
                    .find(|c| c.id == m.command)?;
                Some((cmd.id.clone(), cmd.title.clone()))
            })
            .collect();
        if !panel_menus.is_empty() {
            design::menu_separator(ui);
            for (cid, ctitle) in panel_menus {
                if design::menu_item(ui, &ctitle, String::new(), true).clicked() {
                    actions.push(Action::RunPlugin {
                        plugin: chosen_idx,
                        command: cid,
                        title: format!("{}: {ctitle}", self.plugins[chosen_idx].name()),
                    });
                }
            }
        }
    }
}
