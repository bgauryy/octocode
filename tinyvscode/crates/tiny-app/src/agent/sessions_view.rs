//! Provider-scoped session navigation shared by the chat editor and the right dock.
use super::acp::AcpPhase;
use crate::app::{Action, App};
use crate::look::design::{self, IconButton};
use crate::look::icons;
use crate::shell::smoke::publish_button;
use egui::{Align, Layout, Panel, Role, ScrollArea, TextEdit, Ui, WidgetInfo};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct SessionBrowser {
    open: Option<bool>,
    query: String,
    stale: std::collections::HashSet<usize>,
    archived: bool,
    // Local presentation preferences. The provider still owns its sessions.
    archive_flags: HashMap<String, bool>,
    slot: usize,
}

pub(super) const SESSIONS_LABEL: &str = "Sessions";
const SIDE_BY_SIDE: f32 = 580.0;

impl App {
    pub(super) fn connect_chat_in_place(&mut self) {
        if self.restricted {
            return;
        }
        match self.agent_launch() {
            Ok(launch) => self.ensure_acp_started(launch),
            Err(err) => self.fail(err),
        }
    }

    pub(super) fn session_controls(&mut self, ui: &mut Ui, width: f32, compact: bool) {
        use design::toolbar::{TARGET, control, icon};
        let slot = self.agent.acp.clamp_active_slot();
        if self.authentication_controls(ui, slot) {
            return;
        }
        let Some(state) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        let connected = state.client.is_some();
        let idle = *state.phase == AcpPhase::Idle;
        if !connected && slot == 0 {
            let connect = ui
                .add_enabled_ui(!self.restricted, |ui| {
                    if compact {
                        icon(ui, icons::OPEN, "Connect chat")
                    } else {
                        control(ui, "Connect", "Connect chat", false, f32::INFINITY)
                    }
                })
                .inner;
            publish_button(ui.ctx(), "Connect chat", connect.rect);
            if connect.clicked() {
                if self.in_split_dock() {
                    self.connect_chat_in_place();
                } else {
                    self.actions.push(Action::OpenAgent);
                }
            }
        } else {
            let new = ui
                .add_enabled_ui(connected && idle, |ui| icon(ui, icons::NEW, "New Chat"))
                .inner;
            new.widget_info(|| WidgetInfo::labeled(Role::Button, connected && idle, "New Chat"));
            publish_button(ui.ctx(), "New Chat", new.rect);
            if new.clicked() {
                self.start_new_acp_session();
            }
        }
        let show = self.agent.acp.browser.is_open(width);
        let label = if compact {
            icons::FILES
        } else {
            SESSIONS_LABEL
        };
        let list = control(
            ui,
            label,
            "Show or hide chat sessions",
            show,
            if compact { TARGET } else { f32::INFINITY },
        );
        list.widget_info(|| WidgetInfo::selected(Role::Button, true, show, "Sessions"));
        publish_button(ui.ctx(), "ACP sessions", list.rect);
        if list.clicked() {
            self.agent.acp.browser.open = Some(!show);
        }
        if !self.restricted
            && self.agent.acp.worktree_slots.len() < tiny_git::MAX_SANDBOXES_PER_REPO
            && icon(ui, icons::BRANCH, "New agent in an isolated worktree").clicked()
            && let Err(err) = self.spawn_worktree_acp_slot()
        {
            self.fail(err);
        }
    }

    /// Use the full narrow dock for navigation. A wider editor keeps the conversation beside it.
    pub(super) fn session_navigation(&mut self, ui: &mut Ui) -> bool {
        let wide = ui.available_width() >= SIDE_BY_SIDE;
        if !self.agent.acp.browser.is_open(ui.available_width()) {
            return false;
        }
        if wide {
            Panel::right(
                ui.make_persistent_id(("chat-session-browser", self.agent.acp.connection_id)),
            )
            .default_size(224.0)
            .size_range(180.0..=300.0)
            .show(ui, |ui| self.session_list(ui, false));
        } else {
            let slot = self.agent.acp.clamp_active_slot();
            if self
                .agent
                .acp
                .slot_mut(slot)
                .is_some_and(|s| *s.phase == AcpPhase::Busy)
            {
                let stop = ui.button("Stop").on_hover_text("Stop this response");
                publish_button(ui.ctx(), "Stop", stop.rect);
                if stop.clicked() {
                    self.cancel_active_acp();
                }
            }
            self.session_list(ui, true);
        }
        !wide
    }

    fn session_list(&mut self, ui: &mut Ui, narrow: bool) {
        let slot = self.agent.acp.clamp_active_slot();
        let namespace = self.agent_session_key();
        let session = &mut self.agent.acp;
        let browser = &mut session.browser;
        if browser.slot != slot {
            browser.slot = slot;
            browser.archive_flags.clear();
            browser.query.clear();
        }
        let (client, caps, phase, rows, current, path) = if slot == 0 {
            (
                &session.client,
                &session.capabilities,
                session.phase,
                &session.sessions,
                &session.session_id,
                &self.root,
            )
        } else {
            let wt = &session.worktree_slots[slot - 1];
            (
                &wt.client,
                &wt.capabilities,
                wt.phase,
                &wt.sessions,
                &wt.session_id,
                &wt.sandbox.worktree_path,
            )
        };
        if browser.stale.remove(&slot)
            && caps.can_list_sessions
            && let Some(client) = client
        {
            let _ = client.list_sessions();
        }
        let source = Source {
            connected: client.is_some(),
            idle: phase == AcpPhase::Idle,
            caps,
            rows,
            current: current.as_deref(),
            path,
            namespace: &namespace,
            store: self.store.as_deref(),
        };
        let action = design::padded(ui, |ui| browser.draw(ui, &source, narrow));
        match action {
            Ok(Some(Selection::Refresh)) => {
                if let Some(client) = client
                    && let Err(err) = client.list_sessions()
                {
                    self.fail(err);
                }
            }
            Ok(Some(Selection::New)) => self.start_new_acp_session(),
            Ok(Some(Selection::Open(id))) => self.switch_acp_session(&id),
            Err(err) => self.fail(err),
            Ok(None) => {}
        }
    }
}

struct Source<'a> {
    connected: bool,
    idle: bool,
    caps: &'a tiny_agent::acp::AcpCapabilities,
    rows: &'a [tiny_agent::acp::SessionSummary],
    current: Option<&'a str>,
    path: &'a std::path::Path,
    namespace: &'a str,
    store: Option<&'a tiny_config::Store>,
}

enum Selection {
    New,
    Refresh,
    Open(String),
}

impl SessionBrowser {
    pub(super) fn mark_stale(&mut self, slot: usize) {
        self.stale.insert(slot);
    }

    fn is_open(&self, width: f32) -> bool {
        self.open.unwrap_or(width >= SIDE_BY_SIDE)
    }

    fn heading(&mut self, ui: &mut Ui, source: &Source<'_>, narrow: bool) -> Option<Selection> {
        let mut selection = None;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), design::ROW),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = design::UNIT;
                if ui
                    .add(IconButton::new(icons::CLOSE, "Close sessions"))
                    .clicked()
                {
                    self.open = Some(false);
                }
                let refresh = ui.add_enabled(
                    source.caps.can_list_sessions,
                    IconButton::new(icons::RELOAD, "Refresh sessions"),
                );
                if refresh.clicked() {
                    self.archive_flags.clear();
                    selection = Some(Selection::Refresh);
                }
                let can_create = source.connected && source.idle;
                let create = ui.add_enabled(can_create, IconButton::new(icons::NEW, "New Session"));
                create.widget_info(|| WidgetInfo::labeled(Role::Button, can_create, "New Session"));
                publish_button(ui.ctx(), "New Session", create.rect);
                if create.clicked() {
                    selection = Some(Selection::New);
                    if narrow {
                        self.open = Some(false);
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.strong("Sessions");
                });
            },
        );
        selection
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        source: &Source<'_>,
        narrow: bool,
    ) -> anyhow::Result<Option<Selection>> {
        ui.spacing_mut().item_spacing.y = design::UNIT;
        ui.spacing_mut().interact_size.y = design::ROW;
        let mut selection = self.heading(ui, source, narrow);
        let search = ui.add(
            TextEdit::singleline(&mut self.query)
                .hint_text("Search sessions")
                .desired_width(f32::INFINITY),
        );
        publish_button(ui.ctx(), "Search sessions", search.rect);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = design::UNIT;
            let recent = ui.selectable_value(&mut self.archived, false, "Recent");
            publish_button(ui.ctx(), "Recent sessions", recent.rect);
            let archive = ui.selectable_value(&mut self.archived, true, "Archived");
            publish_button(ui.ctx(), "Archived sessions", archive.rect);
        });
        ui.add_space(design::UNIT);
        let query = self.query.trim().to_lowercase();
        let mut displayed = 0;
        ScrollArea::vertical()
            .auto_shrink([false, true])
            .id_salt(("sessions", self.slot))
            .show(ui, |ui| -> anyhow::Result<()> {
                ui.spacing_mut().item_spacing.y = 0.0;
                for row in source.rows {
                    if !query.is_empty() && !row.title.to_lowercase().contains(&query) {
                        continue;
                    }
                    let flag = if let Some(flag) = self.archive_flags.get(&row.id) {
                        *flag
                    } else {
                        let archived = source
                            .store
                            .map(|s| s.choice(&source.key(&row.id)))
                            .transpose()?
                            .flatten()
                            .is_some();
                        self.archive_flags.insert(row.id.clone(), archived);
                        archived
                    };
                    if self.archived != flag {
                        continue;
                    }
                    displayed += 1;
                    let (clicked, toggle) = row::session_row(ui, source, row, flag);
                    if clicked {
                        if source.current != Some(&row.id) {
                            selection = Some(Selection::Open(row.id.clone()));
                        }
                        if narrow {
                            self.open = Some(false);
                        }
                    }
                    if toggle && let Some(store) = source.store {
                        store.set_choice(&source.key(&row.id), (!flag).then_some("1"))?;
                        self.archive_flags.insert(row.id.clone(), !flag);
                    }
                }
                if displayed == 0 {
                    ui.weak(if !source.connected {
                        "Connect to view sessions."
                    } else if !source.caps.can_list_sessions {
                        "This agent does not list sessions."
                    } else if !query.is_empty() {
                        "No matching sessions."
                    } else if self.archived {
                        "No archived sessions."
                    } else {
                        "No recent sessions."
                    });
                }
                Ok(())
            })
            .inner?;
        Ok(selection)
    }
}

impl Source<'_> {
    fn key(&self, id: &str) -> String {
        format!(
            "chat.archive.{}",
            super::connections::revision(&(self.namespace, self.path, id))
        )
    }
}

mod row;
#[cfg(test)]
mod tests;
