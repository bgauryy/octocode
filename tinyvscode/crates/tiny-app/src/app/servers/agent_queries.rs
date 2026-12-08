//! Read-only `diagnostics` and `lsp` `MCP` queries against `Active` ([`App`]) and `Warm`
//! ([`ParkedWorkspace`]) workspaces (`T6` + `T7` + `V8`: `workspace/symbol` delegation,
//! headless cold-server auto-start, `references`, `documentSymbols`, and `waitForDiagnosticsMs`).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::channel;

use serde_json::{Value, json};
use tiny_agent::window::{DiagnosticsQuery, LspAction, LspQuery};
use tiny_lsp::{Diagnostic, Severity};

use super::{ServerId, Servers, server_key};
use crate::agent::lsp_tools::LspPlan;
use crate::agent::roots::WorkspaceRoots;
use crate::app::App;
use crate::app::server_worker::{HeadlessReply, LspJob};
use crate::app::tabs::Tab;
use crate::app::workspace::ParkedWorkspace;

const MAX_PENDING_HEADLESS: usize = 32;

pub(in crate::app) struct WorkspaceDiagView<'a> {
    pub roots: &'a WorkspaceRoots,
    pub tabs: &'a [Tab],
    pub diagnostics: &'a BTreeMap<PathBuf, Arc<Vec<Diagnostic>>>,
    pub lsp: &'a Servers,
    pub catalog: &'a tiny_lsp::catalog::Catalog,
    pub config_lsp: &'a BTreeMap<String, String>,
    pub restricted: bool,
}

impl WorkspaceDiagView<'_> {
    fn server_status(&self) -> &'static str {
        if self.restricted {
            "restricted"
        } else if !self.lsp.running.is_empty() {
            "running"
        } else if !self.lsp.starting.is_empty() {
            "starting"
        } else {
            "none"
        }
    }

    pub(in crate::app) fn answer_diagnostics(&self, query: &DiagnosticsQuery) -> Value {
        let target_full = query
            .path
            .as_deref()
            .and_then(|raw| self.roots.resolve(raw).ok().map(|r| r.full));
        if query.path.is_some() && target_full.is_none() {
            return json!({
                "diagnostics": [],
                "total": 0,
                "serverStatus": self.server_status(),
            });
        }

        let mut items = Vec::new();
        for (path, list) in self.diagnostics {
            if let Some(only) = &target_full
                && path != only
            {
                continue;
            }
            let Some(rel) = self.roots.relative_shown(path) else {
                continue;
            };
            let version = self.lsp.applied.get(path).and_then(|a| a.version);
            for diag in list.iter() {
                let sev = severity_str(diag.severity);
                if let Some(filter) = query.severity.as_deref()
                    && sev != filter
                {
                    continue;
                }
                items.push(json!({
                    "path": rel,
                    "line": diag.line,
                    "column": diag.column,
                    "endLine": diag.end_line,
                    "endColumn": diag.end_column,
                    "severity": sev,
                    "message": diag.message,
                    "version": version,
                }));
            }
        }

        let total = items.len();
        let start = query.offset.min(total);
        let end = start.saturating_add(query.limit).min(total);
        let page: Vec<Value> = items.into_iter().skip(start).take(end - start).collect();
        let running_names: Vec<String> = self.lsp.running.keys().map(ToString::to_string).collect();

        let mut out = json!({
            "diagnostics": page,
            "total": total,
            "serverStatus": self.server_status(),
            "runningServers": running_names,
        });
        if end < total {
            out["nextOffset"] = json!(end);
        }
        out
    }

    pub(in crate::app) fn prepare_lsp(&self, query: &LspQuery) -> LspPlan {
        if query.action == LspAction::Symbols {
            if !self.restricted
                && let Some((sid, running)) = self
                    .lsp
                    .running
                    .iter()
                    .find(|(_, r)| r.capabilities.workspace_symbol)
            {
                let (tx, rx) = channel();
                running.jobs.push(LspJob::Headless {
                    path: PathBuf::new(),
                    text: None,
                    action: LspAction::Symbols,
                    query: query.query.clone(),
                    line: 1,
                    column: 1,
                    limit: query.limit,
                    reply: HeadlessReply(tx),
                });
                return LspPlan::Dispatched {
                    server_name: sid.to_string(),
                    roots: self.roots.clone(),
                    rx,
                    timeout: tiny_lsp::REQUEST_TIMEOUT,
                };
            }
            let roots = self
                .roots
                .entries
                .iter()
                .map(|e| (e.path.clone(), e.name.clone()))
                .collect();
            return LspPlan::Symbols {
                roots,
                exclude_globs: self.roots.exclude_globs.clone(),
                query: query.query.clone(),
                limit: query.limit,
            };
        }

        if self.restricted {
            return LspPlan::Immediate(json!({
                "result": Value::Null,
                "serverStatus": "restricted",
            }));
        }

        let Some(raw_path) = query.path.as_deref() else {
            return LspPlan::Immediate(json!({ "result": Value::Null, "serverStatus": "invalid" }));
        };
        let Ok(resolved) = self.roots.resolve(raw_path) else {
            return LspPlan::Immediate(json!({
                "result": Value::Null,
                "serverStatus": "not_found",
            }));
        };
        let key = server_key(self.catalog, &resolved.full);
        let server_id = crate::lsp::offer::command_for(
            self.config_lsp,
            |k| self.lsp.chosen.get(k).cloned(),
            &key,
        )
        .map(|cmd| ServerId::of(&cmd));

        let Some(server_id) = server_id else {
            return LspPlan::Immediate(json!({
                "result": Value::Null,
                "serverStatus": "unconfigured",
            }));
        };
        if self.lsp.starting.contains_key(&server_id) {
            return LspPlan::Immediate(json!({
                "result": Value::Null,
                "serverStatus": "starting",
            }));
        }
        let Some(running) = self.lsp.running.get(&server_id) else {
            return LspPlan::Immediate(json!({
                "result": Value::Null,
                "serverStatus": "not_running",
            }));
        };

        let open_text =
            super::super::tabs::editor_ref(self.tabs, &resolved.full).map(|ed| ed.text.clone());
        let (tx, rx) = channel();
        running
            .jobs
            .push(build_headless_job(resolved.full, open_text, query, tx));
        LspPlan::Dispatched {
            server_name: server_id.to_string(),
            roots: self.roots.clone(),
            rx,
            timeout: tiny_lsp::REQUEST_TIMEOUT,
        }
    }
}

fn build_headless_job(
    path: PathBuf,
    text: Option<String>,
    query: &LspQuery,
    tx: std::sync::mpsc::Sender<anyhow::Result<Value>>,
) -> LspJob {
    LspJob::Headless {
        path,
        text,
        action: query.action,
        query: query.query.clone(),
        line: u32::try_from(query.line.unwrap_or(1)).unwrap_or(u32::MAX),
        column: u32::try_from(query.column.unwrap_or(1)).unwrap_or(u32::MAX),
        limit: query.limit,
        reply: HeadlessReply(tx),
    }
}

impl App {
    pub(crate) fn answer_agent_diagnostics(&self, query: &DiagnosticsQuery) -> Value {
        let roots = self.agent.roots_snapshot();
        let catalog = self.lsp_offers.catalog();
        WorkspaceDiagView {
            roots: &roots,
            tabs: &self.tabs,
            diagnostics: &self.diagnostics,
            lsp: &self.lsp,
            catalog: &catalog,
            config_lsp: &self.config.lsp,
            restricted: self.restricted,
        }
        .answer_diagnostics(query)
    }

    pub(crate) fn prepare_agent_lsp(&mut self, query: &LspQuery) -> LspPlan {
        let roots = self.agent.roots_snapshot();
        let catalog = self.lsp_offers.catalog();
        if query.action != LspAction::Symbols
            && !self.restricted
            && let Some(raw_path) = query.path.as_deref()
            && let Ok(resolved) = roots.resolve(raw_path)
        {
            let key = server_key(&catalog, &resolved.full);
            let cmd = crate::lsp::offer::command_for(
                &self.config.lsp,
                |k| self.lsp.chosen.get(k).cloned(),
                &key,
            )
            .or_else(|| self.store.as_ref()?.server_choice(&key))
            .or_else(|| {
                let ctx = crate::lsp::offer::find_context(&self.root, &self.home, true);
                crate::lsp::offer::auto_command_for_file(&catalog, &ctx, &resolved.full)
            });
            if let Some(command) = cmd {
                if !self.config.lsp.contains_key(&key) {
                    self.lsp
                        .chosen
                        .entry(key)
                        .or_insert_with(|| command.clone());
                }
                let server_id = ServerId::of(&command);
                if !self.lsp.running.contains_key(&server_id)
                    && !self.lsp.failed.contains(&server_id)
                {
                    if !self.lsp.starting.contains_key(&server_id) {
                        self.start_lsp(server_id.clone());
                    }
                    let open_text = super::super::tabs::editor_ref(&self.tabs, &resolved.full)
                        .map(|ed| ed.text.clone());
                    let queue = self
                        .lsp
                        .pending_headless
                        .entry(server_id.clone())
                        .or_default();
                    if queue.len() < MAX_PENDING_HEADLESS {
                        let (tx, rx) = channel();
                        queue.push(build_headless_job(resolved.full, open_text, query, tx));
                        return LspPlan::Dispatched {
                            server_name: server_id.to_string(),
                            roots,
                            rx,
                            timeout: tiny_lsp::START_TIMEOUT + tiny_lsp::REQUEST_TIMEOUT,
                        };
                    }
                }
            }
        }
        WorkspaceDiagView {
            roots: &roots,
            tabs: &self.tabs,
            diagnostics: &self.diagnostics,
            lsp: &self.lsp,
            catalog: &catalog,
            config_lsp: &self.config.lsp,
            restricted: self.restricted,
        }
        .prepare_lsp(query)
    }
}

impl ParkedWorkspace {
    pub(in crate::app) fn answer_agent_diagnostics(
        &self,
        roots: &WorkspaceRoots,
        catalog: &tiny_lsp::catalog::Catalog,
        config_lsp: &BTreeMap<String, String>,
        query: &DiagnosticsQuery,
    ) -> Value {
        WorkspaceDiagView {
            roots,
            tabs: &self.tabs,
            diagnostics: &self.diagnostics,
            lsp: &self.lsp,
            catalog,
            config_lsp,
            restricted: self.restricted,
        }
        .answer_diagnostics(query)
    }

    pub(in crate::app) fn prepare_agent_lsp(
        &self,
        roots: &WorkspaceRoots,
        catalog: &tiny_lsp::catalog::Catalog,
        config_lsp: &BTreeMap<String, String>,
        query: &LspQuery,
    ) -> LspPlan {
        WorkspaceDiagView {
            roots,
            tabs: &self.tabs,
            diagnostics: &self.diagnostics,
            lsp: &self.lsp,
            catalog,
            config_lsp,
            restricted: self.restricted,
        }
        .prepare_lsp(query)
    }
}

fn severity_str(sev: Severity) -> &'static str {
    match sev {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Information => "info",
        Severity::Hint => "hint",
    }
}
