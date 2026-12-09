//! View refreshes (replaceable: they never take a queue slot), worker replies for the current
//! instance only, faults, and showing a plugin's panel.

use anyhow::Result;
use tiny_core::plugin::{Placement, ViewItem, ViewNode};

use super::super::super::App;
use super::super::super::tabs::{SideView, Tab};
use crate::host::triggers::PluginRuntimeState;
use crate::host::worker::WorkerReply;

impl App {
    /// Refreshes all views and status items of `plugins[index]`.
    pub(crate) fn refresh_views(&mut self, index: usize, only_missing: bool) {
        let Some(loaded) = self.plugins.get(index) else {
            return;
        };
        if !loaded.is_enabled() || !loaded.has_wasm {
            return;
        }
        let is_v1 = loaded.is_v1();
        let view_ids: Vec<String> = loaded
            .views
            .iter()
            .chain(&loaded.status)
            .filter(|item| {
                if !only_missing {
                    return true;
                }
                if is_v1 {
                    !loaded.view_nodes.contains_key(&item.id)
                } else {
                    !loaded.content.contains_key(&item.id)
                }
            })
            .map(|item| item.id.clone())
            .collect();

        for view in view_ids {
            self.request_view(index, view, is_v1);
        }
    }

    pub(crate) fn refresh_plugin_view_by_id(&mut self, plugin_id: &str, view: &str) {
        let Some(index) = self.plugins.iter().position(|p| p.id == plugin_id) else {
            return;
        };
        if view.is_empty() {
            return self.refresh_views(index, false);
        }
        let is_v1 = self.plugins[index].is_v1();
        self.request_view(index, view.to_owned(), is_v1);
    }

    /// Asks for one view to render again: latest-wins on a running worker, otherwise kept for
    /// the activation it starts.
    fn request_view(&mut self, index: usize, view: String, is_v1: bool) {
        let plugin = &mut self.plugins[index];
        if let Some(worker) = &plugin.worker {
            worker.refresh_view(view, is_v1);
        } else if plugin.has_wasm && plugin.is_enabled() {
            plugin.pending.view(view, is_v1);
            self.ensure_plugin_active(index);
        }
    }

    /// A worker's reply; dropped when its instance has been retired since it was queued.
    pub(crate) fn on_plugin_work(&mut self, plugin: &str, generation: u64, reply: WorkerReply) {
        if !self.is_current_plugin(plugin, generation) {
            return;
        }
        match reply {
            WorkerReply::Output { title, result } => match result {
                Ok(text) => self.open_tab(Tab::Output { title, text }),
                Err(err) => self.fail(err),
            },
            WorkerReply::Result {
                title,
                call,
                result,
            } => self.on_plugin_result(title, &call, result),
            WorkerReply::View { view, result } => self.on_plugin_view(plugin, view, result),
            WorkerReply::Nodes { view, result } => self.on_plugin_nodes(plugin, view, result),
            WorkerReply::Notice {
                plugin_name,
                result,
            } => self.on_plugin_notice(&plugin_name, result),
            WorkerReply::Faulted(error) => self.on_plugin_faulted(plugin, error),
        }
    }

    fn on_plugin_view(&mut self, id: &str, view: String, result: Result<Vec<ViewItem>>) {
        let items = result.unwrap_or_else(|err| vec![ViewItem::Text(format!("{err:#}"))]);
        if let Some(loaded) = self.plugins.iter_mut().find(|p| p.id == id) {
            loaded.content.insert(view, items);
        }
    }

    fn on_plugin_nodes(&mut self, id: &str, view: String, result: Result<Vec<ViewNode>>) {
        let nodes = result.unwrap_or_else(|err| {
            vec![ViewNode::Markdown {
                text: format!("{err:#}"),
            }]
        });
        if let Some(loaded) = self.plugins.iter_mut().find(|p| p.id == id) {
            loaded.view_nodes.insert(view, nodes);
        }
    }

    /// Isolates a plugin whose worker stopped after repeated errors; its tools leave the agent
    /// tool list.
    fn on_plugin_faulted(&mut self, id: &str, error: String) {
        let notice = format!("Plugin `{id}` stopped after repeated errors: {error}");
        if let Some(loaded) = self.plugins.iter_mut().find(|p| p.id == id) {
            drop(loaded.retire());
            loaded.state = PluginRuntimeState::Faulted(error);
        }
        self.clear_plugin_diagnostics(id);
        self.sync_agent_tools_index();
        self.notify(notice, true);
    }

    pub(crate) fn on_plugin_show_panel(&mut self, plugin_id: &str, view_id: &str) {
        let Some(index) = self.plugins.iter().position(|p| p.id == plugin_id) else {
            return;
        };
        let placement = self.plugins[index]
            .views
            .iter()
            .find(|v| view_id.is_empty() || v.id == view_id)
            .map(|v| (v.placement, v.id.clone()));
        let Some((place, target_view)) = placement else {
            return;
        };
        match place {
            Placement::Right => {
                self.show_plugin_right = true;
                self.selected_right_view = Some((plugin_id.to_owned(), target_view));
                self.ui_state.right_panel_focus = crate::app::ui_state::RightPanelFocus::Plugin;
            }
            Placement::Bottom => {
                self.show_plugin_bottom = true;
                self.selected_bottom_view = Some((plugin_id.to_owned(), target_view));
            }
            Placement::Rail => {
                self.show_sidebar = true;
                self.active_rail_plugin = Some((plugin_id.to_owned(), target_view));
            }
            Placement::Side => {
                self.show_sidebar = true;
                self.active_rail_plugin = None;
                self.side_view = SideView::Plugins;
            }
        }
        self.refresh_views(index, false);
    }
}
