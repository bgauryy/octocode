//! A connection's [`Window`]: the window's state through the UI thread, files and search on
//! the connection's own thread.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, PoisonError, RwLock};

use anyhow::{Result, anyhow, bail};
use eframe::egui;
use serde_json::Value;
use tiny_agent::event::{AgentEvent, Outcome};
use tiny_agent::window::{
    CallContext, DiagnosticsQuery, Edit, LspQuery, Notice, ReadResult, SearchQuery, SearchResult,
    Window,
};

mod search;
#[cfg(test)]
pub(super) use search::{clear_last_search_metrics, last_search_metrics, search_batches_seen};

use super::changeset::ChangesetTracker;
use super::fs_access::read_disk;
use super::locks::{FileLocks, edit_disk_locked, write_disk_locked};
use super::lsp_tools::{execute_lsp_plan, run_plugin_tool};
use super::roots::{ResolvedPath, WorkspaceRoots};
use super::{Call, REPLY_WAIT, Request, Ticket, UNNAMED_CLIENT};
use crate::app::Msg;

static NEXT_EVENT_ID: AtomicU64 = AtomicU64::new(1);

/// The [`Window`] of one connection.
#[derive(Clone)]
pub(super) struct Bridge {
    pub(super) home: std::path::PathBuf,
    pub(super) roots: Arc<RwLock<WorkspaceRoots>>,
    pub(super) locks: FileLocks,
    pub(super) changesets: ChangesetTracker,
    pub(super) tx: Sender<Msg>,
    pub(super) ctx: egui::Context,
}

pub(super) fn no_answer(what: &str) -> anyhow::Error {
    anyhow!(
        "the window did not answer within {} seconds; {what}. Try again",
        REPLY_WAIT.as_secs()
    )
}

pub(super) fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl Bridge {
    pub(super) fn roots_snapshot(&self) -> WorkspaceRoots {
        self.roots
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) fn ask<T>(&self, call: impl FnOnce(Sender<T>) -> Call) -> Option<T> {
        let (reply, answer) = channel();
        let ticket = Ticket::default();
        let request = Request {
            ticket: ticket.clone(),
            call: call(reply),
        };
        self.tx.send(Msg::Agent(request)).ok()?;
        self.ctx.request_repaint();
        match answer.recv_timeout(REPLY_WAIT) {
            Ok(value) => Some(value),
            Err(RecvTimeoutError::Timeout) if !ticket.abandon() => answer.recv().ok(),
            Err(_) => None,
        }
    }

    fn tell(&self, call: Call) {
        let _ = self.tx.send(Msg::Agent(Request {
            ticket: Ticket::default(),
            call,
        }));
        self.ctx.request_repaint();
    }

    pub(super) fn record_step<T>(
        &self,
        client: &str,
        tool: &str,
        path: Option<&str>,
        line: Option<usize>,
        diff: bool,
        result: &Result<T>,
    ) {
        let id = format!("mcp.{}", NEXT_EVENT_ID.fetch_add(1, Ordering::Relaxed));
        let outcome = match result {
            Ok(_) => Outcome::Ok(String::new()),
            Err(err) => Outcome::Error(format!("{err:#}")),
        };
        let mut ev = AgentEvent::now(id, client, tool, outcome);
        if let Some(p) = path {
            let line32 = line.and_then(|l| u32::try_from(l).ok());
            ev = ev.with_target(p, line32, diff && result.is_ok());
        }
        self.tell(Call::Record(ev));
    }

    fn client_name(call: &CallContext) -> &str {
        call.client
            .as_ref()
            .map_or(UNNAMED_CLIENT, |c| c.name.as_str())
    }

    pub(super) fn resolve(&self, path: &str) -> Result<ResolvedPath> {
        self.roots_snapshot().resolve(path)
    }

    pub(super) fn write_disk_serialized(
        &self,
        client: &str,
        resolved: &ResolvedPath,
        content: &str,
        expected_revision: Option<&str>,
    ) -> Result<String> {
        let (msg, created) = write_disk_locked(
            &self.home,
            &self.locks,
            &self.changesets,
            client,
            resolved,
            content,
            expected_revision,
        )?;
        self.tell(Call::Wrote { created });
        Ok(msg)
    }

    fn edit_disk_serialized(
        &self,
        client: &str,
        resolved: &ResolvedPath,
        edit: &Edit,
    ) -> Result<String> {
        let msg = edit_disk_locked(
            &self.home,
            &self.locks,
            &self.changesets,
            client,
            resolved,
            edit,
        )?;
        self.tell(Call::Wrote { created: false });
        Ok(msg)
    }

    fn record_tab_changeset(
        &self,
        client: &str,
        resolved: &ResolvedPath,
        had_expected_rev: bool,
    ) -> Option<String> {
        let full = resolved.full.clone();
        let pre = self
            .ask(|reply| Call::Text { full, reply })
            .flatten()
            .map(|(t, _)| t);
        pre.as_deref().and_then(|t| {
            self.changesets
                .record_write(client, resolved, Some(t), had_expected_rev)
        })
    }
}

impl Window for Bridge {
    fn read(
        &mut self,
        call: &CallContext,
        path: &str,
        line: Option<usize>,
        limit: Option<usize>,
    ) -> Result<ReadResult> {
        let res = (|| {
            let resolved = self.resolve(path)?;
            let full_ask = resolved.full.clone();
            let unsaved = match self.ask(|reply| Call::Text {
                full: full_ask,
                reply,
            }) {
                Some(Some((text, unsaved))) => {
                    return Ok(ReadResult::from_text(&text, line, limit, Some(unsaved)));
                }
                Some(None) => Some(false),
                None => None,
            };
            let text = read_disk(&resolved.full, &resolved.shown)?;
            Ok(ReadResult::from_text(&text, line, limit, unsaved))
        })();
        self.record_step(
            Self::client_name(call),
            "read",
            Some(path),
            line,
            false,
            &res,
        );
        res
    }

    fn search(&mut self, call: &CallContext, query: &SearchQuery) -> Result<SearchResult> {
        let res = self.search_inner(call, query);
        self.record_step(
            Self::client_name(call),
            "search",
            query.path.as_deref(),
            None,
            false,
            &res,
        );
        res
    }

    fn edit(&mut self, call: &CallContext, path: &str, edit: &Edit) -> Result<String> {
        let client = Self::client_name(call);
        let res = (|| {
            let resolved = self.resolve(path)?;
            let tab_warn =
                self.record_tab_changeset(client, &resolved, edit.expected_revision.is_some());
            let asked = self.ask(|reply| Call::Edit {
                full: resolved.full.clone(),
                shown: resolved.shown.clone(),
                edit: edit.clone(),
                reply,
            });
            match asked {
                Some(Some(result)) => result.map(|ok| append_note(ok, tab_warn)),
                Some(None) => self.edit_disk_serialized(client, &resolved, edit),
                None => Err(no_answer("nothing was changed")),
            }
        })();
        self.record_step(client, "edit", Some(path), None, true, &res);
        res
    }

    fn write(
        &mut self,
        call: &CallContext,
        path: &str,
        content: &str,
        expected_revision: Option<&str>,
    ) -> Result<String> {
        let client = Self::client_name(call);
        let res = (|| {
            let resolved = self.resolve(path)?;
            let tab_warn =
                self.record_tab_changeset(client, &resolved, expected_revision.is_some());
            let asked = self.ask(|reply| Call::Write {
                full: resolved.full.clone(),
                shown: resolved.shown.clone(),
                content: content.to_owned(),
                expected_revision: expected_revision.map(str::to_owned),
                reply,
            });
            match asked {
                Some(Some(result)) => result.map(|ok| append_note(ok, tab_warn)),
                Some(None) => {
                    self.write_disk_serialized(client, &resolved, content, expected_revision)
                }
                None => Err(no_answer("nothing was written")),
            }
        })();
        self.record_step(client, "write", Some(path), None, true, &res);
        res
    }

    fn context(&mut self, call: &CallContext) -> Result<Value> {
        let res = self
            .ask(|reply| Call::Context { reply })
            .ok_or_else(|| no_answer("no context was read"));
        self.record_step(Self::client_name(call), "context", None, None, false, &res);
        res
    }

    fn diagnostics(&mut self, call: &CallContext, query: &DiagnosticsQuery) -> Result<Value> {
        let q = query.clone();
        let res = self
            .ask(|reply| Call::Diagnostics { query: q, reply })
            .ok_or_else(|| no_answer("no diagnostics were read"));
        self.record_step(
            Self::client_name(call),
            "diagnostics",
            query.path.as_deref(),
            None,
            false,
            &res,
        );
        res
    }

    fn lsp(&mut self, call: &CallContext, query: &LspQuery) -> Result<Value> {
        let q = query.clone();
        let res = (|| {
            let plan = self
                .ask(|reply| Call::Lsp { query: q, reply })
                .ok_or_else(|| no_answer("the window did not answer `lsp`"))?;
            execute_lsp_plan(plan)
        })();
        self.record_step(
            Self::client_name(call),
            "lsp",
            query.path.as_deref(),
            query.line,
            false,
            &res,
        );
        res
    }

    fn open(
        &mut self,
        call: &CallContext,
        path: &str,
        line: Option<usize>,
        diff: bool,
    ) -> Result<String> {
        let res = (|| {
            let resolved = self.resolve(path)?;
            if !diff && !resolved.full.is_file() {
                bail!("{path} is not a file of the open folder");
            }
            self.ask(|reply| Call::Open {
                full: resolved.full,
                shown: resolved.shown,
                line,
                diff,
                reply,
            })
            .unwrap_or_else(|| Err(no_answer("nothing was opened")))
        })();
        self.record_step(
            Self::client_name(call),
            "open",
            Some(path),
            line,
            diff,
            &res,
        );
        res
    }

    fn notify(&mut self, call: &CallContext, notice: &Notice) -> Result<Option<String>> {
        let (answer, answers) = channel();
        let client = Self::client_name(call).to_owned();
        let res = (|| {
            self.ask(|posted| Call::Notify {
                notice: notice.clone(),
                client: client.clone(),
                posted,
                answer,
            })
            .ok_or_else(|| no_answer("the notification was not posted"))?;
            answers
                .recv()
                .map_err(|_| anyhow!("the window closed before the user answered"))
        })();
        self.record_step(&client, "notify", None, None, false, &res);
        res
    }

    fn plugin_tools(&self) -> Vec<tiny_agent::plugin_tools::DynamicToolSpec> {
        tiny_agent::plugin_tools::load_index(&self.home)
    }

    fn plugin_tool(
        &mut self,
        call: &CallContext,
        plugin_id: &str,
        tool_name: &str,
        arguments: &serde_json::Map<String, Value>,
    ) -> Result<Value> {
        let label = format!("{plugin_id}:{tool_name}");
        let res = run_plugin_tool(self, plugin_id, tool_name, arguments);
        self.record_step(Self::client_name(call), &label, None, None, false, &res);
        res
    }
}

fn append_note(base: String, note: Option<String>) -> String {
    match note {
        Some(n) if base.is_empty() => n,
        Some(n) => format!("{base}\n{n}"),
        None => base,
    }
}
