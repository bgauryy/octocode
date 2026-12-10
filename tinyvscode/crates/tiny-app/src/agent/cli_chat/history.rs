//! Saved CLI conversations of the workspace folder: an in-memory copy the list reads every
//! frame, and one writer thread per folder that loads them and applies every change in the
//! order it was made. The UI thread never opens a store transaction here.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{SystemTime, UNIX_EPOCH};

use tiny_core::agent::cli::headless::Provider;
use tiny_core::config::{CliHistoryEntry, CliHistoryTurn, MAX_CLI_HISTORY, Store};

use super::session::{Outcome, Session, Turn};
use super::{CliChat, MAX_SESSIONS};

enum Op {
    Save(Box<CliHistoryEntry>),
    Archive(String, bool),
    Delete(String),
    #[cfg(test)]
    Flush(Sender<()>),
}

enum Back {
    Loaded(Vec<CliHistoryEntry>),
    Failed(String),
}

pub(crate) struct History {
    pub folder: PathBuf,
    /// Newest first.
    pub entries: Vec<CliHistoryEntry>,
    pub loaded: bool,
    /// The last write that failed, for the list to say.
    pub error: Option<String>,
    ops: Sender<Op>,
    back: Receiver<Back>,
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn next_history_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let serial = NEXT.fetch_add(1, Ordering::Relaxed);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{:x}-{:x}-{serial:x}", time.as_nanos(), std::process::id())
}

impl History {
    fn spawn(store: Arc<Store>, folder: PathBuf, ctx: &egui::Context) -> Self {
        let (ops, inbox) = mpsc::channel::<Op>();
        let (reply, back) = mpsc::channel();
        let ctx = ctx.clone();
        let at = folder.clone();
        std::thread::spawn(move || {
            let loaded = store
                .cli_history(&at)
                .map_or_else(|err| Back::Failed(err.to_string()), Back::Loaded);
            let _ = reply.send(loaded);
            ctx.request_repaint();
            for op in inbox {
                let done = match op {
                    Op::Save(entry) => store.save_cli_history(&entry),
                    Op::Archive(id, archived) => {
                        store.set_cli_history_archived(&id, archived).map(drop)
                    }
                    Op::Delete(id) => store.remove_cli_history(&id).map(drop),
                    #[cfg(test)]
                    Op::Flush(done) => {
                        let _ = done.send(());
                        Ok(())
                    }
                };
                if let Err(err) = done {
                    let _ = reply.send(Back::Failed(err.to_string()));
                    ctx.request_repaint();
                }
            }
        });
        Self {
            folder,
            entries: Vec::new(),
            loaded: false,
            error: None,
            ops,
            back,
        }
    }

    pub(crate) fn entry(&self, id: &str) -> Option<&CliHistoryEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    fn send(&mut self, op: Op) {
        if self.ops.send(op).is_err() {
            self.error = Some("The history writer stopped.".into());
        }
    }

    /// Takes what the writer sent back. Entries saved before the load arrived stay.
    fn poll(&mut self) -> bool {
        let mut loaded = false;
        while let Ok(back) = self.back.try_recv() {
            match back {
                Back::Loaded(stored) => {
                    for entry in stored {
                        if self.entry(&entry.id).is_none() {
                            self.entries.push(entry);
                        }
                    }
                    self.entries.sort_by_key(|e| std::cmp::Reverse(e.updated));
                    self.loaded = true;
                    loaded = true;
                }
                Back::Failed(error) => {
                    self.loaded = true;
                    self.error = Some(error);
                }
            }
        }
        loaded
    }

    /// Blocks until every change sent so far is written.
    #[cfg(test)]
    pub(crate) fn flush(&mut self) {
        let (done, wait) = mpsc::channel();
        self.send(Op::Flush(done));
        let _ = wait.recv_timeout(std::time::Duration::from_secs(10));
    }
}

impl CliChat {
    /// Binds the saved conversations of `folder`, once per folder; nothing without a store.
    pub(crate) fn attach(
        &mut self,
        store: Option<&Arc<Store>>,
        folder: &Path,
        ctx: &egui::Context,
    ) {
        if self.history.as_ref().is_some_and(|h| h.folder == folder)
            || folder.as_os_str().is_empty()
        {
            return;
        }
        self.history = store.map(|store| History::spawn(Arc::clone(store), folder.into(), ctx));
    }

    pub(super) fn poll_history(&mut self) {
        let Some(history) = self.history.as_mut() else {
            return;
        };
        if !history.poll() {
            return;
        }
        // Tabs restored from the window's checkpoint get their turns back.
        for session in &mut self.sessions {
            if session.turns.is_empty()
                && let Some(entry) = session.history.as_deref().and_then(|id| history.entry(id))
            {
                session.turns = turns(entry);
                session.updated = entry.updated;
            }
        }
    }

    /// Saves session `at`'s conversation; it gets an entry id on its first save.
    pub(crate) fn record(&mut self, at: usize) {
        let (Some(history), Some(session)) = (self.history.as_mut(), self.sessions.get_mut(at))
        else {
            return;
        };
        if session.turns.is_empty() {
            return;
        }
        let id = session.history.get_or_insert_with(next_history_id).clone();
        let created = history.entry(&id).map_or_else(now, |e| e.created);
        let entry = CliHistoryEntry {
            id: id.clone(),
            workspace: CliHistoryEntry::workspace_key(&history.folder),
            cwd: history.folder.clone(),
            provider: session.provider.executable().into(),
            resume: session.resume.clone(),
            title: session.title(120),
            turns: session.turns.iter().map(saved_turn).collect(),
            created,
            updated: session.updated.max(created),
            archived: false,
        }
        .bounded();
        history.entries.retain(|e| e.id != id);
        history.entries.insert(0, entry.clone());
        if history.entries.len() > MAX_CLI_HISTORY
            && let Some((at, _)) = history
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, e)| (e.archived, e.updated, &e.id))
        {
            history.entries.remove(at);
        }
        history.send(Op::Save(Box::new(entry)));
    }

    /// Archives or restores a saved conversation. Archiving closes its tab when idle.
    pub(crate) fn archive_entry(&mut self, id: &str, archived: bool) {
        if archived
            && let Some(at) = self
                .sessions
                .iter()
                .position(|s| s.history.as_deref() == Some(id))
        {
            if self.sessions[at].running() {
                return;
            }
            self.close(at);
        }
        if let Some(history) = self.history.as_mut() {
            if let Some(entry) = history.entries.iter_mut().find(|e| e.id == id) {
                entry.archived = archived;
            }
            history.send(Op::Archive(id.into(), archived));
        }
    }

    /// Deletes a saved conversation; its open tab, if idle, closes too.
    pub(crate) fn delete_entry(&mut self, id: &str) {
        if let Some(at) = self
            .sessions
            .iter()
            .position(|s| s.history.as_deref() == Some(id))
        {
            if self.sessions[at].running() {
                return;
            }
            self.close(at);
        }
        if let Some(history) = self.history.as_mut() {
            history.entries.retain(|e| e.id != id);
            history.send(Op::Delete(id.into()));
        }
    }

    /// Shows saved conversation `id`: its open tab, or a new one with its turns and the
    /// CLI's resume id. Returns false when it cannot open (no such entry, unknown CLI, or
    /// every tab is running).
    pub(crate) fn reopen(&mut self, id: &str) -> bool {
        if let Some(at) = self
            .sessions
            .iter()
            .position(|s| s.history.as_deref() == Some(id))
        {
            self.active = at;
            return true;
        }
        let Some(entry) = self.history.as_ref().and_then(|h| h.entry(id)).cloned() else {
            return false;
        };
        let Some(provider) = Provider::ALL
            .into_iter()
            .find(|p| p.executable() == entry.provider)
        else {
            return false;
        };
        let mut session = Session::new(self.next_id, provider);
        session.turns = turns(&entry);
        session.resume = entry.resume;
        session.history = Some(entry.id);
        session.updated = entry.updated;
        if self.active().fresh() {
            session.draft = std::mem::take(&mut self.active_mut().draft);
            let at = self.active;
            self.sessions[at] = session;
        } else {
            if self.sessions.len() >= MAX_SESSIONS {
                let Some(idle) = self.sessions.iter().position(|s| !s.running()) else {
                    return false;
                };
                self.sessions.remove(idle);
            }
            self.sessions.push(session);
            self.active = self.sessions.len() - 1;
        }
        self.next_id += 1;
        true
    }
}

fn saved_turn(turn: &Turn) -> CliHistoryTurn {
    CliHistoryTurn {
        prompt: turn.prompt.clone(),
        reply: turn.reply.clone(),
        outcome: match &turn.outcome {
            Outcome::Done => "done".into(),
            Outcome::Stopped => "stopped".into(),
            Outcome::Running => "running".into(),
            Outcome::Failed(_) => "failed".into(),
        },
    }
}

fn turns(entry: &CliHistoryEntry) -> Vec<Turn> {
    entry
        .turns
        .iter()
        .map(|saved| Turn {
            prompt: saved.prompt.clone(),
            reply: saved.reply.clone(),
            outcome: match saved.outcome.as_str() {
                "done" => Outcome::Done,
                "stopped" | "running" => Outcome::Stopped,
                _ => Outcome::Failed("CLI turn failed".into()),
            },
            ..Turn::default()
        })
        .collect()
}
