//! Unified Secondary Side Bar (`Right Panel`): combines `Agent`, `Activity`, and `Placement::Right`
//! plugin views (`Workspace Radar`, etc.) into one resizable `300px` right-hand container so
//! panels never double-stack or squeeze the central editor area.

use eframe::egui::{
    Align, Layout, Popup, ScrollArea, Sense, Ui, UiBuilder, Vec2, scroll_area::ScrollBarVisibility,
};

use tiny_core::plugin::Placement;

use crate::agent::AgentTab;
use crate::app::ui_state::RightPanelFocus;
use crate::app::{Action, App};
use crate::shell::smoke::publish_button;
use tiny_ui::design::{self, IconButton};
use tiny_ui::icons;

type RightPluginTab = (usize, String, String, String);

impl App {
    pub(crate) fn has_right_plugin_views(&self) -> bool {
        self.plugins
            .iter()
            .any(|plugin| plugin.has_views(Placement::Right))
    }

    pub(crate) fn is_right_panel_open(&self) -> bool {
        self.show_agent_panel || (self.show_plugin_right && self.has_right_plugin_views())
    }

    pub(crate) fn toggle_right_panel(&mut self) {
        if self.is_right_panel_open() {
            self.show_agent_panel = false;
            self.show_plugin_right = false;
        } else {
            self.show_agent_panel = true;
            if self.has_right_plugin_views() {
                self.show_plugin_right = true;
            }
            self.ui_state.right_panel_focus = RightPanelFocus::Agent;
        }
    }

    /// Toggles a plugin view from a `StatusClick::ToggleView` status-bar item: hides the container
    /// when that exact view is already open and focused, and opens/focuses it otherwise.
    pub(crate) fn toggle_plugin_status_view(&mut self, plugin_id: &str, view_id: &str) {
        let Some(index) = self.plugins.iter().position(|p| p.id == plugin_id) else {
            return;
        };
        let Some((place, target_view)) = self.plugins[index]
            .views
            .iter()
            .find(|v| view_id.is_empty() || v.id == view_id)
            .map(|v| (v.placement, v.id.clone()))
        else {
            return;
        };
        match place {
            Placement::Right => {
                let plugin_focused = self.is_right_panel_open()
                    && (!self.show_agent_panel
                        || self.ui_state.right_panel_focus == RightPanelFocus::Plugin);
                let active_pair = self.active_right_plugin_pair();
                if plugin_focused
                    && active_pair
                        .as_ref()
                        .is_some_and(|(p, v)| p == plugin_id && v == &target_view)
                {
                    self.show_plugin_right = false;
                    self.show_agent_panel = false;
                    return;
                }
            }
            Placement::Bottom => {
                if self.show_plugin_bottom
                    && self
                        .selected_bottom_view
                        .as_ref()
                        .is_some_and(|(p, v)| p == plugin_id && v == &target_view)
                {
                    self.show_plugin_bottom = false;
                    return;
                }
            }
            Placement::Rail => {
                if self.show_sidebar
                    && self
                        .active_rail_plugin
                        .as_ref()
                        .is_some_and(|(p, v)| p == plugin_id && v == &target_view)
                {
                    self.show_sidebar = false;
                    return;
                }
            }
            Placement::Side => {}
        }
        self.actions.push(Action::PluginShowView {
            plugin_id: plugin_id.to_owned(),
            view_id: target_view,
        });
    }

    fn right_plugin_tabs(&self) -> Vec<RightPluginTab> {
        self.plugins
            .iter()
            .enumerate()
            .filter(|(_, p)| p.is_enabled())
            .flat_map(|(p_idx, p)| {
                p.views
                    .iter()
                    .filter(|v| v.placement == Placement::Right)
                    .map(move |v| {
                        let label = if v.title.is_empty() {
                            p.name().to_owned()
                        } else {
                            v.title.clone()
                        };
                        (p_idx, p.id.clone(), v.id.clone(), label)
                    })
            })
            .collect()
    }

    fn active_right_plugin_pair(&self) -> Option<(String, String)> {
        let tabs = self.right_plugin_tabs();
        if tabs.is_empty() {
            return None;
        }
        let idx = self
            .selected_right_view
            .as_ref()
            .and_then(|(pid, vid)| tabs.iter().position(|(_, p, v, _)| p == pid && v == vid))
            .unwrap_or(0);
        Some((tabs[idx].1.clone(), tabs[idx].2.clone()))
    }

    /// Draws the unified Right Panel (`Agent` | `Activity` | `Placement::Right` plugin views).
    pub(crate) fn right_panel(&mut self, ui: &mut Ui) {
        self.with_dock_chat(|app| app.draw_right_panel(ui));
    }

    fn draw_right_panel(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        ui.painter()
            .vline(rect.left() + 0.5, rect.y_range(), design::line(ui));
        let acp_mode = self.structured_profile_selected() || self.agent.acp.client.is_some();
        if !acp_mode || (self.chat_editor_index().is_some() && !self.in_split_dock()) {
            self.agent.tab = AgentTab::Activity;
        }
        let plugin_tabs = self.right_plugin_tabs();
        let has_plugins = !plugin_tabs.is_empty() && self.show_plugin_right;
        let showing_agent = self.show_agent_panel
            && (!has_plugins || self.ui_state.right_panel_focus == RightPanelFocus::Agent);
        let active_plugin_idx = self
            .selected_right_view
            .as_ref()
            .and_then(|(pid, vid)| {
                plugin_tabs
                    .iter()
                    .position(|(_, p, v, _)| p == pid && v == vid)
            })
            .unwrap_or(0);

        let mut actions = Vec::new();
        let space = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        self.draw_right_panel_header(
            ui,
            acp_mode,
            showing_agent,
            &plugin_tabs,
            active_plugin_idx,
            &mut actions,
        );
        ui.spacing_mut().item_spacing.y = space;
        ui.painter()
            .hline(rect.x_range(), ui.cursor().top(), design::line(ui));

        if showing_agent || plugin_tabs.is_empty() {
            match self.agent.tab {
                AgentTab::Activity => self.agent_activity_body(ui),
                AgentTab::Chat => self.agent_chat_body(ui),
            }
        } else {
            let (chosen_idx, chosen_plugin, chosen_view, _) = &plugin_tabs[active_plugin_idx];
            ScrollArea::vertical()
                .id_salt(("plugin-panel", "right", chosen_plugin, chosen_view))
                .auto_shrink(false)
                .show(ui, |ui| {
                    design::tight(ui, |ui| {
                        self.render_single_plugin_view(ui, *chosen_idx, chosen_view, &mut actions);
                    });
                });
        }
        self.actions.extend(actions);
    }

    fn plugin_tab_buttons(
        &mut self,
        ui: &mut Ui,
        plugin_tabs: &[RightPluginTab],
        active_plugin_idx: usize,
        showing_agent: bool,
    ) {
        for (t_idx, (t_p_idx, plugin_key, view_key, label)) in plugin_tabs.iter().enumerate() {
            let sel = !showing_agent && t_idx == active_plugin_idx;
            // The same tab as Chat and Activity beside it: one size, one look.
            let resp = design::tab(ui, design::TabKind::View, label, sel, false, label).response;
            let menu_key = crate::shell::menu::key::plugin_panel(*t_p_idx, view_key);
            let menu_p = *t_p_idx;
            crate::shell::menu::attach_row(ui, &resp, menu_key, move || {
                crate::shell::menu::Target::PluginPanel { plugin: menu_p }
            });
            if resp.clicked() {
                self.show_plugin_right = true;
                self.selected_right_view = Some((plugin_key.clone(), view_key.clone()));
                self.ui_state.right_panel_focus = RightPanelFocus::Plugin;
            }
        }
    }

    fn draw_right_panel_header(
        &mut self,
        ui: &mut Ui,
        acp_mode: bool,
        showing_agent: bool,
        plugin_tabs: &[RightPluginTab],
        active_plugin_idx: usize,
        actions: &mut Vec<Action>,
    ) {
        let bar_rect = ui
            .allocate_exact_size(Vec2::new(ui.available_width(), design::TAB), Sense::hover())
            .0;
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(bar_rect.shrink2(Vec2::new(design::UNIT * 1.5, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                // The tabs scroll sideways in the room left of the buttons: more tabs than fit
                // must not widen the panel, which would slide it under the editor.
                let buttons = 2.0 * (design::ICON_BUTTON + design::UNIT);
                let room = (ui.available_width() - buttons).max(0.0);
                ScrollArea::horizontal()
                    .id_salt("right-panel-tabs")
                    .max_width(room)
                    .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.set_min_height(design::TAB);
                        ui.horizontal_centered(|ui| {
                            if acp_mode
                                && (self.chat_editor_index().is_none() || self.in_split_dock())
                            {
                                let sel = showing_agent && self.agent.tab == AgentTab::Chat;
                                let resp = design::tab(
                                    ui,
                                    design::TabKind::View,
                                    "Chat",
                                    sel,
                                    false,
                                    "Chat with the coding agent",
                                )
                                .response;
                                publish_button(ui.ctx(), "Agent tab", resp.rect);
                                if resp.clicked() {
                                    self.show_agent_panel = true;
                                    self.ui_state.right_panel_focus = RightPanelFocus::Agent;
                                    self.agent.tab = AgentTab::Chat;
                                }
                            }
                            let act_sel = showing_agent && self.agent.tab == AgentTab::Activity;
                            let act_label = if self.agent.activity.is_empty() {
                                "Activity".to_owned()
                            } else {
                                format!("Activity ({})", self.agent.activity.len())
                            };
                            let act_resp = design::tab(
                                ui,
                                design::TabKind::View,
                                &act_label,
                                act_sel,
                                false,
                                "Tool calls of every connected agent",
                            )
                            .response;
                            publish_button(ui.ctx(), "Activity tab", act_resp.rect);
                            if act_resp.clicked() {
                                self.show_agent_panel = true;
                                self.ui_state.right_panel_focus = RightPanelFocus::Agent;
                                self.agent.tab = AgentTab::Activity;
                            }
                            self.plugin_tab_buttons(
                                ui,
                                plugin_tabs,
                                active_plugin_idx,
                                showing_agent,
                            );
                        });
                    });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close = ui.add(IconButton::new(icons::CLOSE, "Hide right panel"));
                    publish_button(ui.ctx(), "Hide agent panel", close.rect);
                    if close.clicked() {
                        self.show_agent_panel = false;
                        self.show_plugin_right = false;
                    }
                    if showing_agent || plugin_tabs.is_empty() {
                        if acp_mode && self.agent.tab == AgentTab::Chat && !self.in_split_dock() {
                            let open = ui.add(IconButton::new(icons::OPEN, "Open Chat as Editor"));
                            publish_button(ui.ctx(), "Open Chat as Editor", open.rect);
                            if open.clicked() {
                                actions.push(Action::OpenChatEditor);
                            }
                        }
                    } else if let Some((c_idx, c_plugin, c_view, _)) =
                        plugin_tabs.get(active_plugin_idx)
                    {
                        let more = ui.add(IconButton::new(icons::MORE, "Panel actions"));
                        Popup::menu(&more).show(|ui| {
                            self.draw_panel_more_menu(ui, *c_idx, c_plugin, c_view, actions);
                        });
                    }
                });
            },
        );
        if showing_agent || plugin_tabs.is_empty() {
            let width = ui.available_width();
            design::toolbar::row(ui, |ui| {
                self.agent_panel_toolbar_buttons(ui, self.agent.tab, width);
            });
        }
    }
}
