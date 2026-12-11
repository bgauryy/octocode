//! Independent CLI chat state; provider CLIs own authentication, tools and conversations.
//! Several sessions run side by side, each bound to its own CLI.
pub(crate) mod accounts;
mod checkpoint;
mod composer;
mod discovery;
mod history;
mod mcp;
mod queue;
pub(crate) mod session;
pub(crate) mod strip;
mod view;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
};
use tiny_core::agent::cli::headless::Provider;

pub(crate) use history::History;
pub(crate) use session::{Outcome, Session};

type Catalog = Vec<(Provider, Option<PathBuf>)>;

/// The most sessions open at once; each may hold a running CLI process.
pub(crate) const MAX_SESSIONS: usize = 8;

pub(crate) struct CliChat {
    pub open: bool,
    pub available: Catalog,
    pub sessions: Vec<Session>,
    pub active: usize,
    next_id: u64,
    poll_cursor: usize,
    discovery: Option<Receiver<Catalog>>,
    pub focus: bool,
    /// The workspace folder's saved conversations, once a store is attached.
    pub history: Option<History>,
}
impl Default for CliChat {
    fn default() -> Self {
        Self {
            open: false,
            available: Provider::ALL.into_iter().map(|p| (p, None)).collect(),
            sessions: vec![Session::new(0, Provider::ALL[0])],
            active: 0,
            next_id: 1,
            poll_cursor: 0,
            discovery: None,
            focus: false,
            history: None,
        }
    }
}
impl CliChat {
    pub fn discover(&mut self, ctx: &egui::Context) {
        if self.discovery.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.discovery = Some(rx);
        std::thread::spawn(move || {
            let paths = discovery::search_dirs(|name| std::env::var_os(name));
            let path = std::env::join_paths(paths).unwrap_or_default();
            let found = Provider::ALL
                .into_iter()
                .map(|p| (p, tiny_core::lsp::which(p.executable(), &path)))
                .collect();
            let _ = tx.send(found);
            ctx.request_repaint();
        });
    }
    pub fn discovering(&self) -> bool {
        self.discovery.is_some()
    }
    /// Where this provider's CLI is installed, once discovery found it.
    pub fn program(&self, provider: Provider) -> Option<&PathBuf> {
        self.available
            .iter()
            .find(|(p, _)| *p == provider)
            .and_then(|(_, path)| path.as_ref())
    }
    /// The CLIs the panel and the top bar offer: what discovery found, less the ones the
    /// person switched off (`[cli_chat] disabled`, by executable).
    pub fn shown(&self, disabled: &std::collections::BTreeSet<String>) -> Catalog {
        self.available
            .iter()
            .filter(|(p, _)| !disabled.contains(p.executable()))
            .cloned()
            .collect()
    }
    pub fn first_installed(&self) -> Option<Provider> {
        self.available
            .iter()
            .find(|(_, path)| path.is_some())
            .map(|(p, _)| *p)
    }
    pub fn active(&self) -> &Session {
        &self.sessions[self.active.min(self.sessions.len() - 1)]
    }
    pub fn active_mut(&mut self) -> &mut Session {
        self.active = self.active.min(self.sessions.len() - 1);
        &mut self.sessions[self.active]
    }
    /// A new session with `provider`, made active. At [`MAX_SESSIONS`] the oldest idle one
    /// makes room; when every one runs, the active one is reused only if fresh.
    pub fn new_session(&mut self, provider: Provider) {
        if self.active().fresh() {
            self.active_mut().provider = provider;
            return;
        }
        if let Some(at) = self.sessions.iter().position(Session::fresh) {
            self.active = at;
            self.sessions[at].provider = provider;
            return;
        }
        if self.sessions.len() >= MAX_SESSIONS {
            let Some(idle) = self.sessions.iter().position(|s| !s.running()) else {
                return;
            };
            self.sessions.remove(idle);
        }
        self.sessions.push(Session::new(self.next_id, provider));
        self.next_id += 1;
        self.active = self.sessions.len() - 1;
    }
    /// Shows the latest session with `provider`, or starts one.
    pub fn open_provider(&mut self, provider: Provider) {
        if let Some(at) = self.sessions.iter().rposition(|s| s.provider == provider) {
            self.active = at;
        } else {
            self.new_session(provider);
        }
    }
    /// Closes a session, stopping its CLI. One empty session always stays.
    pub fn close(&mut self, at: usize) {
        if at >= self.sessions.len() {
            return;
        }
        let provider = self.sessions[at].provider;
        self.sessions.remove(at);
        if self.sessions.is_empty() {
            self.sessions.push(Session::new(self.next_id, provider));
            self.next_id += 1;
        }
        if self.active > at || self.active >= self.sessions.len() {
            self.active = self.active.saturating_sub(1);
        }
    }
    fn poll_discovery(&mut self) {
        if let Some(found) = self.discovery.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.available = found;
            self.discovery = None;
            let installed = self.first_installed();
            for session in &mut self.sessions {
                if session.fresh()
                    && let Some(provider) = installed
                    && !self
                        .available
                        .iter()
                        .any(|(p, path)| *p == session.provider && path.is_some())
                {
                    session.provider = provider;
                }
            }
        }
    }

    #[cfg(test)]
    pub fn poll(&mut self, ctx: &egui::Context) {
        let _ = self.poll_slice(ctx, 64);
    }

    /// Fair, count-bounded drain shared by visible and hidden workspace schedulers.
    pub fn poll_slice(&mut self, ctx: &egui::Context, limit: usize) -> (usize, bool) {
        self.poll_discovery();
        self.poll_history();
        let mut processed = 0;
        let mut empty = 0;
        while processed < limit && empty < self.sessions.len() {
            let index = self.poll_cursor % self.sessions.len();
            self.poll_cursor = self.poll_cursor.wrapping_add(1);
            let session = &mut self.sessions[index];
            let event = session.run.as_ref().map(|run| run.events.try_recv());
            match event {
                Some(Ok(event)) => {
                    if session.apply(event) {
                        self.record(index);
                    }
                    processed += 1;
                    empty = 0;
                }
                Some(Err(mpsc::TryRecvError::Disconnected)) => {
                    session.finish();
                    self.record(index);
                    processed += 1;
                    empty = 0;
                }
                _ => empty += 1,
            }
        }
        if processed == limit && limit > 0 {
            ctx.request_repaint();
        }
        (processed, processed == limit && limit > 0)
    }

    pub fn running(&self) -> bool {
        self.sessions.iter().any(Session::running)
    }
    pub fn wake(ctx: &egui::Context) -> Arc<dyn Fn() + Send + Sync> {
        let ctx = ctx.clone();
        Arc::new(move || ctx.request_repaint())
    }
}

#[cfg(test)]
mod tests;
