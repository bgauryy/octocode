//! Provider-scoped session navigation shared by the chat editor and the right dock.
use super::acp::AcpPhase;
use crate::app::App;
use crate::shell::smoke::publish_button;
use egui::{Panel, Ui};
use std::collections::HashMap;
use tiny_ui::design;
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
    /// The session whose title is being edited, and the text so far.
    renaming: Option<(String, String)>,
    /// The listing the stored titles were last shown over.
    titled: Option<(usize, usize)>,
    /// An export being written.
    saving: Option<export::Saving>,
    bodies: search::BodySearch,
    /// Other chats that match the search, from the agent.
    others: search::AgentSearch,
}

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

    /// Use the full narrow dock for navigation. A wider editor keeps the conversation beside it.
    pub(super) fn session_navigation(&mut self, ui: &mut Ui) -> bool {
        let wide = ui.available_width() >= SIDE_BY_SIDE;
        if !self.agent.acp.browser.is_open(ui.available_width()) {
            return false;
        }
        if wide {
            Panel::right(ui.make_persistent_id("chat-session-browser"))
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
        let slot = self.agent.acp.clamp_active_slot();
        let parked = if slot == 0 && !self.restricted {
            self.open_chat_choices()
        } else {
            Vec::new()
        };
        let others = self.other_profile_chats();
        let namespace = self.agent_history_key();
        let root = self.history_root(slot);
        self.settle_export();
        self.show_stored_titles(slot, &namespace, &root);
        let badges = self.session_badges(slot);
        let session = &mut self.agent.acp;
        let browser = &mut session.browser;
        if browser.slot != slot {
            browser.slot = slot;
            browser.archive_flags.clear();
            browser.archive_rev = browser.archive_rev.wrapping_add(1);
            browser.query.clear();
            browser.renaming = None;
        }
        let (client, caps, phase, rows, current, entries) = if slot == 0 {
            (
                &session.client,
                &session.capabilities,
                session.phase,
                &session.sessions,
                &session.session_id,
                &session.entries,
            )
        } else {
            let wt = &session.worktree_slots[slot - 1];
            (
                &wt.client,
                &wt.capabilities,
                wt.phase,
                &wt.sessions,
                &wt.session_id,
                &wt.entries,
            )
        };
        if browser.stale.remove(&slot)
            && caps.can_list_sessions
            && let Some(client) = client
        {
            let _ = client.list_sessions();
        }
        let query = browser.query.clone();
        browser.bodies.update(ui.ctx(), &query, entries);
        if let Some(asked) = browser.others.due(&query, std::time::Instant::now())
            && caps.can_search_sessions
            && let Some(client) = client
            && let Err(error) = client.search_sessions(&asked, search::LIMIT)
        {
            browser.others.answer(&asked, Err(error.to_string()), 0);
        }
        if browser.others.waiting() {
            ui.ctx().request_repaint_after(search::REST);
        }
        let source = Source {
            parked: &parked,
            others: &others,
            connected: client.is_some(),
            idle: phase == AcpPhase::Idle,
            parallel,
            caps,
            rows,
            current: current.as_deref(),
            path: &root,
            namespace: &namespace,
            store: self.store.as_deref(),
            badges: &badges,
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
            Ok(Some(selection)) => self.apply_history(slot, (&namespace, &root), selection),
            Err(err) => self.fail(err),
            Ok(None) => {}
        }
    }
}

mod source;
pub(in crate::agent) use source::OpenChat;
use source::{Selection, Source};

impl SessionBrowser {
    pub(in crate::agent) fn follow_navigation(&mut self, previous: &Self) {
        self.open = previous.open;
        self.archived = previous.archived;
        self.query.clone_from(&previous.query);
    }

    pub(super) fn mark_stale(&mut self, slot: usize) {
        self.stale.insert(slot);
    }

    fn is_open(&self, width: f32) -> bool {
        self.open.unwrap_or(width >= SIDE_BY_SIDE)
    }
}

impl Source<'_> {
    fn key(&self, id: &str) -> String {
        titles::key("archive", self.namespace, self.path, id)
    }
}

mod actions;
mod browser;
mod export;
mod filters;
mod header;
#[cfg(test)]
mod history_tests;
mod profiles;
pub(in crate::agent) mod row;
mod search;
#[cfg(test)]
mod tests;
mod titles;
