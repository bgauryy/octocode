//! Provider-scoped session navigation shared by the chat editor and the right dock.
use super::acp::AcpPhase;
use crate::app::{Action, App};
use crate::shell::smoke::publish_button;
use egui::{Align, Layout, Panel, Role, Ui, WidgetInfo};
use std::collections::HashMap;
use tiny_ui::design::{self, IconButton};
use tiny_ui::icons;

#[derive(Default)]
pub(super) struct SessionBrowser {
    pub(super) open: Option<bool>,
    query: String,
    stale: std::collections::HashSet<usize>,
    archived: bool,
    // Local presentation preferences. The provider still owns its sessions.
    archive_flags: HashMap<String, bool>,
    archive_rev: u64,
    slot: usize,
    cache: filters::FilteredCache,
}

pub(super) const SESSIONS_LABEL: &str = "Sessions";
pub(super) const SIDE_BY_SIDE: f32 = 580.0;

impl App {
    pub(crate) fn connect_chat_in_place(&mut self) {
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
        let parallel = self.parallel_chat_navigation();
        let slot = self.agent.acp.clamp_active_slot();
        if self.authentication_controls(ui, slot) {
            return;
        }
        let Some(state) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        let connected = state.client.is_some();
        let idle = *state.phase == AcpPhase::Idle || parallel;
        if connected {
            let new = ui
                .add_enabled_ui(idle, |ui| icon(ui, icons::NEW, "New Chat"))
                .inner;
            new.widget_info(|| WidgetInfo::labeled(Role::Button, idle, "New Chat"));
            publish_button(ui.ctx(), "New Chat", new.rect);
            if new.clicked() {
                self.start_new_acp_session();
            }
        } else {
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
                if slot > 0 {
                    if let Err(err) = self.reconnect_worktree_chat(slot) {
                        self.fail(err);
                    }
                } else if self.in_split_dock() {
                    self.connect_chat_in_place();
                } else {
                    self.actions.push(Action::OpenAgent);
                }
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
            && self.agent.acp.worktree_slots.len() < tiny_core::git::MAX_SANDBOXES_PER_REPO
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
            .default_size(248.0)
            .size_range(180.0..=300.0)
            .show(ui, |ui| self.session_list(ui, false));
        } else {
            let slot = self.agent.acp.clamp_active_slot();
            match self.agent.acp.slot_mut(slot).map(|s| *s.phase) {
                Some(AcpPhase::Busy) => {
                    let stop = ui.button("Stop").on_hover_text("Stop this response");
                    publish_button(ui.ctx(), "Stop", stop.rect);
                    if stop.clicked() {
                        self.cancel_active_acp();
                    }
                }
                Some(AcpPhase::Cancelling) => {
                    ui.horizontal(|ui| {
                        ui.label("Stopping…");
                        let disconnect = ui
                            .button("Disconnect")
                            .on_hover_text("End the connection to this agent");
                        publish_button(ui.ctx(), "Disconnect", disconnect.rect);
                        if disconnect.clicked() {
                            self.disconnect_stopping_chat();
                        }
                    });
                }
                _ => {}
            }
            self.session_list(ui, true);
        }
        !wide
    }

    fn session_list(&mut self, ui: &mut Ui, narrow: bool) {
        let parallel = self.parallel_chat_navigation();
        for (id, title, status) in self.open_chat_choices() {
            let response = ui
                .add(egui::Button::new(format!("{title} · {status}")).truncate())
                .on_hover_text(format!(
                    "Switch to {title}. The current agent keeps running."
                ));
            publish_button(ui.ctx(), &format!("open-chat:{id}"), response.rect);
            if response.clicked() {
                self.restore_parallel_chat(id);
                return;
            }
        }
        let slot = self.agent.acp.clamp_active_slot();
        let namespace = self.agent_history_key();
        let session = &mut self.agent.acp;
        let browser = &mut session.browser;
        if browser.slot != slot {
            browser.slot = slot;
            browser.archive_flags.clear();
            browser.archive_rev = browser.archive_rev.wrapping_add(1);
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
            parallel,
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
            Ok(Some(Selection::Fork)) => self.fork_active_acp_session(),
            Ok(Some(Selection::Open(id))) => self.switch_acp_session(&id),
            Err(err) => self.fail(err),
            Ok(None) => {}
        }
    }
}

mod source;
use source::{Selection, Source};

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
                    self.archive_rev = self.archive_rev.wrapping_add(1);
                    selection = Some(Selection::Refresh);
                }
                let can_create = source.connected && (source.idle || source.parallel);
                let create = ui.add_enabled(can_create, IconButton::new(icons::NEW, "New Session"));
                create.widget_info(|| WidgetInfo::labeled(Role::Button, can_create, "New Session"));
                publish_button(ui.ctx(), "New Session", create.rect);
                if create.clicked() {
                    selection = Some(Selection::New);
                }
                if source.caps.can_compact_session {
                    let can_fork = source.connected && source.idle && source.current.is_some();
                    let icon = IconButton::new(icons::BRANCH, "Fork current session");
                    let fork = ui.add_enabled(can_fork, icon);
                    publish_button(ui.ctx(), "Fork Session", fork.rect);
                    if fork.clicked() {
                        selection = Some(Selection::Fork);
                    }
                }
                if narrow && matches!(selection, Some(Selection::New | Selection::Fork)) {
                    self.open = Some(false);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.strong("Chat history");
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
        self.filters(ui);
        ui.add_space(design::UNIT);
        self.cache.sync(
            self.slot,
            self.archived,
            &self.query,
            source,
            &mut self.archive_flags,
            self.archive_rev,
        )?;
        if self.cache.entries.is_empty() {
            ui.weak(if !source.connected {
                "Connect to view sessions."
            } else if !source.caps.can_list_sessions {
                "This agent does not list sessions."
            } else if !self.query.trim().is_empty() {
                "No matching sessions."
            } else if self.archived {
                "No archived sessions."
            } else {
                "No recent sessions."
            });
            return Ok(selection);
        }
        let row_h = if self.cache.has_dates { 10.0 } else { 7.5 } * design::UNIT;
        let mut toggled: Option<(String, bool)> = None;
        let mut close_after = false;
        let entries = &self.cache.entries;
        tiny_ui::list::virtual_list(
            ui,
            egui::Id::unique(("sessions", self.slot)),
            row_h,
            entries.len(),
            None,
            None,
            |ui, range| {
                ui.spacing_mut().item_spacing.y = design::UNIT;
                for entry in &entries[range] {
                    match *entry {
                        filters::ListEntry::Group(group) => {
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), row_h),
                                Layout::bottom_up(Align::Min),
                                |ui| {
                                    ui.add_space(design::UNIT);
                                    ui.weak(group);
                                },
                            );
                        }
                        filters::ListEntry::Session {
                            index,
                            archived,
                            age,
                        } => {
                            let row = &source.rows[index];
                            let (clicked, toggle) =
                                row::session_row(ui, source, row, archived, age, row_h);
                            if clicked {
                                if source.current != Some(&row.id) {
                                    selection = Some(Selection::Open(row.id.clone()));
                                }
                                if narrow {
                                    close_after = true;
                                }
                            }
                            if toggle {
                                toggled = Some((row.id.clone(), archived));
                            }
                        }
                    }
                }
            },
        );
        if close_after {
            self.open = Some(false);
        }
        if let Some((id, flag)) = toggled
            && let Some(store) = source.store
        {
            store.set_choice(&source.key(&id), (!flag).then_some("1"))?;
            self.archive_flags.insert(id, !flag);
            self.archive_rev = self.archive_rev.wrapping_add(1);
        }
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

mod filters;
mod row;
#[cfg(test)]
mod tests;
