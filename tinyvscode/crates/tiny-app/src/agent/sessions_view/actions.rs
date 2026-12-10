//! What the history list asks of the chat: stored titles, renames, exports and the badges
//! that say what each session is doing.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{Selection, titles};
use crate::agent::acp::AcpPhase;
use crate::app::App;
use tiny_core::agent::acp::AcpEvent;

impl App {
    /// The folder slot `slot` works in: the workspace, or its worktree.
    pub(super) fn history_root(&self, slot: usize) -> PathBuf {
        slot.checked_sub(1)
            .and_then(|index| self.agent.acp.worktree_slots.get(index))
            .map_or_else(|| self.root.clone(), |wt| wt.sandbox.worktree_path.clone())
    }

    /// What each session of slot `slot` is doing: the open one runs, waits for an approval
    /// or holds queued messages; a parked one may hold queued messages.
    pub(super) fn session_badges(&mut self, slot: usize) -> HashMap<String, String> {
        let mut badges = HashMap::new();
        let Some(s) = self.agent.acp.slot_mut(slot) else {
            return badges;
        };
        for (id, waiting) in s.queue.parked_waiting() {
            badges.insert(id.to_owned(), format!("queued {waiting}"));
        }
        if let Some(id) = s.session_id.clone() {
            let doing = if !s.pending.is_empty() {
                Some("waiting for approval")
            } else if matches!(*s.phase, AcpPhase::Busy | AcpPhase::Compacting) {
                Some("running")
            } else {
                None
            };
            let queued = (!s.queue.is_empty()).then(|| format!("queued {}", s.queue.len()));
            let badge = match (doing, queued) {
                (Some(doing), Some(queued)) => Some(format!("{doing} · {queued}")),
                (Some(doing), None) => Some(doing.to_owned()),
                (None, queued) => queued,
            };
            if let Some(badge) = badge {
                badges.insert(id, badge);
            }
        }
        badges
    }

    /// Shows the stored titles over a listing the first time it is drawn.
    pub(super) fn show_stored_titles(&mut self, slot: usize, namespace: &str, path: &Path) {
        let store = self.store.clone();
        let Some(s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        let listing = (s.sessions.as_ptr().addr(), s.sessions.len());
        let browser = &mut self.agent.acp.browser;
        if browser.titled == Some(listing) {
            return;
        }
        browser.titled = Some(listing);
        let Some(mut s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        if let Err(error) = titles::apply(s.sessions, store.as_deref(), namespace, path) {
            s.push_entry(crate::agent::acp::ChatEntry::note(
                crate::agent::acp::NoteKind::Error,
                format!("Could not read the session titles. {error}"),
            ));
        }
    }

    /// Reports an export the worker finished.
    pub(super) fn settle_export(&mut self) {
        let browser = &mut self.agent.acp.browser;
        let Some(done) = browser
            .saving
            .as_ref()
            .and_then(|saving| saving.get().cloned())
        else {
            return;
        };
        browser.saving = None;
        match done {
            Ok(path) => self.notify(format!("Saved the chat to {}", path.display()), false),
            Err(error) => self.notify(error, true),
        }
    }

    /// Does what the history list asked for that needs more than the list.
    pub(super) fn apply_history(
        &mut self,
        slot: usize,
        (namespace, path): (&str, &Path),
        selection: Selection,
    ) {
        match selection {
            Selection::Rename(id, title) if self.renames_on_agent(slot) => {
                let Some(s) = self.agent.acp.slot_mut(slot) else {
                    return;
                };
                // A blank title keeps the one the agent has.
                if let Some(client) = s.client.as_ref()
                    && !title.trim().is_empty()
                    && let Err(error) = client.rename_session(&id, title.trim())
                {
                    self.fail(error);
                }
            }
            Selection::Rename(id, title) => {
                let Some(store) = self.store.clone() else {
                    return self.notify("Session titles need the window's store", true);
                };
                match titles::rename(&store, (namespace, path, &id), &title) {
                    Ok(Some(title)) => {
                        if let Some(s) = self.agent.acp.slot_mut(slot)
                            && let Some(row) = s.sessions.iter_mut().find(|row| row.id == id)
                        {
                            row.title = title;
                        }
                        let browser = &mut self.agent.acp.browser;
                        browser.archive_rev = browser.archive_rev.wrapping_add(1);
                    }
                    // The provider's own title returns with the next listing.
                    Ok(None) => self.agent.acp.browser.mark_stale(slot),
                    Err(error) => self.fail(error),
                }
            }
            Selection::Export(format) => {
                self.agent.acp.browser.saving = self.export_chat(slot, format);
            }
            Selection::Restore(generation) => self.restore_parallel_chat(generation),
            Selection::New => self.start_new_acp_session(),
            Selection::Fork => self.fork_active_acp_session(),
            Selection::Open(id) => self.switch_acp_session(&id),
            Selection::Profile(profile, generation) => {
                self.open_profile_chat(&profile, generation);
            }
            Selection::Refresh => {}
        }
    }

    /// The agent keeps titles itself (`tinyeditor/sessionRename`): a rename goes to it.
    fn renames_on_agent(&mut self, slot: usize) -> bool {
        self.agent
            .acp
            .slot_mut(slot)
            .is_some_and(|s| s.capabilities.can_rename_sessions && s.client.is_some())
    }

    /// The agent's answers to a search of every chat and to a rename.
    pub(in crate::agent) fn on_history_event(&mut self, slot: usize, event: AcpEvent) {
        match event {
            AcpEvent::SessionsSearched {
                query,
                results,
                unsearched,
            } => {
                self.agent
                    .acp
                    .browser
                    .others
                    .answer(&query, results, unsearched);
            }
            AcpEvent::SessionRenamed { session_id, result } => match result {
                Ok(title) => {
                    if let Some(s) = self.agent.acp.slot_mut(slot)
                        && let Some(row) = s.sessions.iter_mut().find(|row| row.id == session_id)
                    {
                        row.title = title;
                    }
                    let browser = &mut self.agent.acp.browser;
                    browser.archive_rev = browser.archive_rev.wrapping_add(1);
                }
                Err(error) => self.notify(format!("Could not rename the chat. {error}"), true),
            },
            _ => {}
        }
    }

    /// Ends the running turn's retry wait now, when the agent allows it
    /// (`tinyeditor/retryNow`). Returns whether it was asked.
    pub(crate) fn retry_now(&mut self, slot: usize) -> bool {
        let Some(s) = self.agent.acp.slot_mut(slot) else {
            return false;
        };
        let (Some(client), Some(sid)) = (s.client.as_ref(), s.session_id.as_deref()) else {
            return false;
        };
        if !s.capabilities.can_retry_now || s.turn.retry().is_none() {
            return false;
        }
        match client.retry_now(sid) {
            Ok(()) => true,
            Err(error) => {
                self.fail(error);
                false
            }
        }
    }
}
