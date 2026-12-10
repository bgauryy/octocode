//! A connection's [`Window`]: the window's state through the UI thread, files and search on
//! the connection's own thread.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, PoisonError, RwLock};

use anyhow::{Result, anyhow};
use serde_json::Value;
use tiny_agent::changeset::ChangesetTracker;
use tiny_agent::event::{AgentEvent, Outcome};
use tiny_agent::window::{
    CallContext, DiagnosticsQuery, Edit, LspQuery, Notice, OcrLines, OcrQuery, ReadResult,
    SearchQuery, SearchResult, WasmEvalQuery, Window,
};

mod scoped_context;
mod search;
pub use search::{clear_last_search_metrics, last_search_metrics, search_batches_seen};

use super::fs_access::read_disk_paged;
use super::locks::{FileLocks, edit_disk_locked, write_disk_locked};
use super::lsp_tools::{execute_lsp_plan, run_plugin_tool, run_wasm_eval};
use super::roots::{ResolvedPath, WorkspaceRoots};
use super::{Call, DiagPulse, DispatchFn, REPLY_WAIT, Request, Ticket, UNNAMED_CLIENT, WakeFn};

static NEXT_EVENT_ID: AtomicU64 = AtomicU64::new(1);

/// The [`Window`] of one connection, decoupled from GUI types via [`DispatchFn`] and [`WakeFn`].
#[derive(Clone)]
pub struct Bridge {
    pub home: std::path::PathBuf,
    pub worktree: bool,
    pub has_plugin_host: bool,
    pub roots: Arc<RwLock<WorkspaceRoots>>,
    pub locks: FileLocks,
    pub changesets: ChangesetTracker,
    pub diag_pulse: Arc<DiagPulse>,
    pub dispatch: DispatchFn,
    pub wake: WakeFn,
}

pub fn no_answer(what: &str) -> anyhow::Error {
    anyhow!(
        "the window did not answer within {} seconds; {what}. Try again",
        REPLY_WAIT.as_secs()
    )
}

pub fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl Bridge {
    pub fn roots_snapshot(&self) -> WorkspaceRoots {
        self.roots
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn ask<T>(&self, call: impl FnOnce(Sender<T>) -> Call) -> Option<T> {
        let (reply, answer) = channel();
        let ticket = Ticket::default();
        let request = Request {
            ticket: ticket.clone(),
            call: call(reply),
        };
        if !(self.dispatch)(request) {
            return None;
        }
        (self.wake)();
        match answer.recv_timeout(REPLY_WAIT) {
            Ok(value) => Some(value),
            Err(RecvTimeoutError::Timeout) if !ticket.abandon() => answer.recv().ok(),
            Err(_) => None,
        }
    }

    pub fn tell(&self, call: Call) {
        let _ = (self.dispatch)(Request {
            ticket: Ticket::default(),
            call,
        });
        (self.wake)();
    }

    pub fn record_step<T>(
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

    pub(super) fn tracked<T>(
        &self,
        call: &CallContext,
        tool: &str,
        path: Option<&str>,
        line: Option<usize>,
        diff: bool,
        res: Result<T>,
    ) -> Result<T> {
        self.record_step(Self::client_name(call), tool, path, line, diff, &res);
        res
    }

    pub fn resolve(&self, path: &str) -> Result<ResolvedPath> {
        self.roots_snapshot().resolve(path)
    }

    pub fn write_disk_serialized(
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
                .record_write(client, resolved.as_tracked(), Some(t), had_expected_rev)
        })
    }
}

impl Window for Bridge {
    fn relative_path(&mut self, path: &str) -> Result<String> {
        self.roots_snapshot().relative_of(path)
    }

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
            let unsaved = match Bridge::ask(self, |reply| Call::Text {
                full: full_ask,
                reply,
            }) {
                Some(Some((text, unsaved))) => {
                    return Ok(ReadResult::from_text(&text, line, limit, Some(unsaved)));
                }
                Some(None) => Some(false),
                None => None,
            };
            read_disk_paged(&resolved.full, &resolved.shown, line, limit, unsaved)
        })();
        self.tracked(call, "read", Some(path), line, false, res)
    }

    fn search(&mut self, call: &CallContext, query: &SearchQuery) -> Result<SearchResult> {
        let res = self.search_inner(call, query);
        self.tracked(call, "search", query.path.as_deref(), None, false, res)
    }

    fn edit(&mut self, call: &CallContext, path: &str, edit: &Edit) -> Result<String> {
        let client = Self::client_name(call);
        let res = (|| {
            let resolved = self.resolve(path)?;
            let tab_warn =
                self.record_tab_changeset(client, &resolved, edit.expected_revision.is_some());
            let asked = Bridge::ask(self, |reply| Call::Edit {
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
            let asked = Bridge::ask(self, |reply| Call::Write {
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
        let client = Self::client_name(call);
        let res = Bridge::ask(self, |reply| Call::Context { reply })
            .map(|context| scoped_context::for_bridge(context, self, client))
            .ok_or_else(|| no_answer("no context was read"));
        self.record_step(client, "context", None, None, false, &res);
        res
    }

    fn diagnostics(&mut self, call: &CallContext, query: &DiagnosticsQuery) -> Result<Value> {
        if query.wait_for_diagnostics_ms > 0 {
            let since = self.diag_pulse.current();
            let wait_ms = query.wait_for_diagnostics_ms.min(5_000);
            self.diag_pulse.wait_since(
                since,
                std::time::Duration::from_millis(wait_ms),
                &call.cancel,
            );
        }
        anyhow::ensure!(!call.is_cancelled(), "diagnostics cancelled");
        let q = query.clone();
        let res = Bridge::ask(self, |reply| Call::Diagnostics { query: q, reply })
            .ok_or_else(|| no_answer("no diagnostics were read"));
        self.tracked(call, "diagnostics", query.path.as_deref(), None, false, res)
    }

    fn debug(&mut self, call: &CallContext, args: &Value) -> Result<Value> {
        anyhow::ensure!(!call.is_cancelled(), "debug cancelled");
        Bridge::ask(self, |reply| Call::Debug {
            args: args.clone(),
            cancel: call.cancel.clone(),
            reply,
        })
        .ok_or_else(|| no_answer("the workspace did not answer debug"))?
    }

    fn lsp(&mut self, call: &CallContext, query: &LspQuery) -> Result<Value> {
        let q = query.clone();
        let res = (|| {
            let plan = Bridge::ask(self, |reply| Call::Lsp { query: q, reply })
                .ok_or_else(|| no_answer("the window did not answer `lsp`"))?;
            execute_lsp_plan(plan, call)
        })();
        self.tracked(call, "lsp", query.path.as_deref(), query.line, false, res)
    }

    fn open(
        &mut self,
        call: &CallContext,
        path: &str,
        line: Option<usize>,
        diff: bool,
    ) -> Result<String> {
        let res = super::lsp_tools::run_open(self, path, line, diff);
        self.tracked(call, "open", Some(path), line, diff, res)
    }

    fn notify(&mut self, call: &CallContext, notice: &Notice) -> Result<Option<String>> {
        let client = Self::client_name(call).to_owned();
        let res = super::lsp_tools::run_notify(self, call, notice, &client);
        self.record_step(&client, "notify", None, None, false, &res);
        res
    }

    fn wasm_eval(&mut self, call: &CallContext, query: &WasmEvalQuery) -> Result<Value> {
        let res = run_wasm_eval(self, query);
        self.tracked(
            call,
            "wasm_eval",
            query.wasm_path.as_deref(),
            None,
            false,
            res,
        )
    }

    fn offers(&self, tool: &str) -> bool {
        tool == "ocr" && super::ocr::engine().is_some()
    }
    fn ocr(&mut self, call: &CallContext, query: &OcrQuery) -> Result<OcrLines> {
        super::ocr::run(self, call, query)
    }

    fn plugin_tools(&self) -> Vec<tiny_agent::plugin_tools::DynamicToolSpec> {
        if self.has_plugin_host {
            tiny_agent::plugin_tools::load_index(&self.home)
        } else {
            Vec::new()
        }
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

    fn a2a(
        &mut self,
        call: &CallContext,
        arguments: &serde_json::Map<String, Value>,
    ) -> Result<Value> {
        let client = Self::client_name(call);
        let res = scoped_context::run_a2a(self, client, arguments);
        self.record_step(client, "a2a", None, None, false, &res);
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
