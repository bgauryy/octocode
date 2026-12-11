//! The window side of the MCP server: the socket coding agents reach through `tinyeditor --mcp`,
//! and the answers to their tool calls against this window.

mod acp;
mod acp_auth;
mod activity_label;
mod all_sessions;
mod changes;
pub(crate) mod chat_plan;
mod chat_tabs;
pub(crate) mod cli_chat;
mod composer;
pub(crate) mod connections;
mod context_files;
pub(crate) mod context_meter;
#[cfg(any(test, feature = "scripted"))]
mod demo;
#[cfg(any(test, feature = "scripted"))]
pub(crate) mod design_lab;
mod editor_context;
mod empty_chat;
mod header;
mod inline_review;
pub(crate) mod mode_switch;
pub(crate) mod panel;
mod panel_chat;
pub(crate) mod provider_icons;
pub(crate) mod revert;
mod session_model;
mod sessions_view;
mod transcript;
mod ui;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, PoisonError, RwLock};

use anyhow::Result;
use eframe::egui;
pub(crate) use tiny_core::agent::changeset;
use tiny_core::agent::changeset::ChangesetTracker;
use tiny_core::agent::event::ActivityLog;
#[cfg(test)]
pub(crate) use tiny_core::bridge::locks;
use tiny_core::bridge::roots::WorkspaceRoots;
pub(crate) use tiny_core::bridge::{
    Bridge, Call, DiagPulse, FileLocks, ListenerHandle, Request, Ticket, bridge_impl as bridge,
    lsp_tools, roots,
};

use crate::app::Msg;

#[cfg(test)]
pub(crate) use acp::NoteKind;
pub(crate) use acp::{AcpPhase, AcpSession, AgentTab, ChatEntry};
pub(crate) use ui::{handle, handle_call};

fn gui_dispatch(tx: Sender<Msg>) -> tiny_core::bridge::DispatchFn {
    Arc::new(move |req| tx.send(Msg::Agent(req)).is_ok())
}

fn gui_wake(ctx: egui::Context) -> tiny_core::bridge::WakeFn {
    Arc::new(move || ctx.request_repaint())
}

/// The window's MCP server, activity log, and ACP state.
#[derive(Default)]
pub(crate) struct Agent {
    #[cfg(any(test, feature = "scripted"))]
    design_lab: Option<design_lab::Lab>,
    pub(crate) cli_chat: cli_chat::CliChat,
    pub(crate) all_sessions: all_sessions::AllSessions,
    listener: ListenerHandle,
    roots: Arc<RwLock<WorkspaceRoots>>,
    locks: FileLocks,
    pub(crate) changesets: ChangesetTracker,
    pub(crate) diag_pulse: Arc<DiagPulse>,
    pub(crate) build_semaphore: Option<Arc<tiny_core::agent::exec::BuildSemaphore>>,
    bridge_meta: Option<(PathBuf, Sender<Msg>, egui::Context, bool)>,
    pub(crate) waiting: HashMap<String, Sender<Option<String>>>,
    pub(crate) next: u64,
    pub(crate) activity: ActivityLog,
    pub(crate) tab: AgentTab,
    pub(crate) terminal_id: Option<u64>,
    pub(crate) acp: AcpSession,
    pub(crate) connections: connections::Connections,
    pending_context: Option<editor_context::Attachment>,
}

impl Agent {
    /// Starts the `MCP` listener(s) for `roots` (`SingleFolder` or `MultiRoot`).
    #[cfg(test)]
    pub(crate) fn start_with_roots(
        home: &Path,
        roots: WorkspaceRoots,
        tx: Sender<Msg>,
        ctx: egui::Context,
        has_plugin_host: bool,
    ) -> Result<Self> {
        let mut agent = Self::default();
        agent.start_socket(home, roots, tx, ctx, has_plugin_host)?;
        Ok(agent)
    }

    /// Binds listeners to the workspace state also used by chat, Activity and hunk reviews.
    pub(crate) fn start_socket(
        &mut self,
        home: &Path,
        roots: WorkspaceRoots,
        tx: Sender<Msg>,
        ctx: egui::Context,
        has_plugin_host: bool,
    ) -> Result<()> {
        let socket_roots = roots.socket_roots();
        self.update_roots(roots);
        let mut bridge = self.make_bridge(home.to_owned(), tx.clone(), ctx.clone());
        bridge.has_plugin_host = has_plugin_host;
        let mut listener = ListenerHandle::default();
        listener.ensure_bound(home, &socket_roots, &bridge)?;
        self.listener = listener;
        self.bridge_meta = Some((home.to_owned(), tx, ctx, has_plugin_host));
        Ok(())
    }

    /// Builds a [`Bridge`] sharing this workspace's live roots, locks, and changeset tracker.
    pub(crate) fn make_bridge(&self, home: PathBuf, tx: Sender<Msg>, ctx: egui::Context) -> Bridge {
        Bridge {
            home,
            worktree: false,
            has_plugin_host: true,
            roots: Arc::clone(&self.roots),
            locks: self.locks.clone(),
            changesets: self.changesets.clone(),
            diag_pulse: Arc::clone(&self.diag_pulse),
            dispatch: gui_dispatch(tx),
            wake: gui_wake(ctx),
        }
    }

    /// Builds a confined [`Bridge`] rooted at a single worktree path (`AgentSandbox` slot).
    pub(crate) fn make_sandbox_bridge(
        &self,
        home: PathBuf,
        worktree_root: &Path,
        exclude_globs: Vec<String>,
        tx: Sender<Msg>,
        ctx: egui::Context,
    ) -> Bridge {
        let sb_roots = WorkspaceRoots::single(worktree_root, exclude_globs);
        Bridge {
            home,
            worktree: true,
            has_plugin_host: true,
            roots: Arc::new(RwLock::new(sb_roots)),
            locks: FileLocks::default(),
            changesets: self.changesets.clone(),
            diag_pulse: Arc::clone(&self.diag_pulse),
            dispatch: gui_dispatch(tx),
            wake: gui_wake(ctx),
        }
    }

    pub(crate) fn shared_build_semaphore(
        &mut self,
        max_slots: usize,
    ) -> Arc<tiny_core::agent::exec::BuildSemaphore> {
        Arc::clone(
            self.build_semaphore
                .get_or_insert_with(|| tiny_core::agent::exec::BuildSemaphore::new(max_slots)),
        )
    }

    pub(crate) fn roots_snapshot(&self) -> WorkspaceRoots {
        self.roots
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Updates live workspace roots + `exclude_globs` and binds sockets for any newly added root.
    pub(crate) fn update_roots(&mut self, next: WorkspaceRoots) {
        let socket_roots = next.socket_roots();
        *self.roots.write().unwrap_or_else(PoisonError::into_inner) = next;
        if self.listener.primary_socket().is_some()
            && let Some((home, tx, ctx, has_plugin_host)) = &self.bridge_meta
        {
            let mut bridge = self.make_bridge(home.clone(), tx.clone(), ctx.clone());
            bridge.has_plugin_host = *has_plugin_host;
            let _ = self.listener.ensure_bound(home, &socket_roots, &bridge);
        }
    }

    /// Closes all MCP sockets and stops their accept threads while preserving Activity and ACP state.
    pub(crate) fn stop_socket(&mut self) {
        self.listener.stop();
    }

    /// Primary socket path for `TINYEDITOR_SOCKET` in terminals and ACP sessions.
    pub(crate) fn socket(&self) -> Option<&Path> {
        self.listener.primary_socket()
    }

    pub(crate) fn answered(&mut self, key: &str, button: Option<String>) {
        if let Some(answer) = self.waiting.remove(key) {
            let _ = answer.send(button);
        }
    }
}

#[cfg(test)]
mod tests;
