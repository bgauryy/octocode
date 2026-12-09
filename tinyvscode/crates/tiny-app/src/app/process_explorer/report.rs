//! Formatting the `Developer: Open Process Explorer` report off the UI thread.

use std::fmt::Write as _;
use std::path::PathBuf;

use tiny_core::config::RECOMMENDED_MAX_PLUGINS;

use super::ProcTable;

pub(super) struct LspSnap {
    pub(super) id: String,
    pub(super) pid: Option<u32>,
    pub(super) open_docs: usize,
    pub(super) generation: u64,
}

pub(super) struct PluginSnap {
    pub(super) id: String,
    pub(super) enabled: bool,
    pub(super) mode: &'static str,
    pub(super) rejected: u64,
}

pub(super) struct TermSnap {
    pub(super) id: u64,
    pub(super) title: String,
    pub(super) shell_pid: Option<u32>,
}

pub(super) struct ReportInput {
    pub(super) active_profile: String,
    pub(super) home: PathBuf,
    pub(super) exclude_globs: Vec<String>,
    pub(super) open_tabs: usize,
    pub(super) warm_workspaces: usize,
    pub(super) search_workers: usize,
    pub(super) acp_pid: Option<u32>,
    pub(super) lsp_max_rss_mb: usize,
    pub(super) lsp_servers: Vec<LspSnap>,
    pub(super) plugins: Vec<PluginSnap>,
    pub(super) terminals: Vec<TermSnap>,
}

impl ReportInput {
    pub(super) fn build_report(&self) -> String {
        let mut out = String::with_capacity(2560);
        let table = ProcTable::snapshot();
        let pid = std::process::id();
        let (_, rss, cpu) = table.tree_stats(pid);

        let _ = writeln!(out, "=== tinyeditor Process Explorer ===");
        let _ = writeln!(out, "Active Stack Profile : {}", self.active_profile);
        let _ = writeln!(out, "Profile Home         : {}", self.home.display());
        let _ = writeln!(
            out,
            "Telemetry / Ghost AI : disabled (0 background telemetry or ghost-text threads)"
        );
        let _ = writeln!(
            out,
            "Search Exclusions    : {} active globs ({})",
            self.exclude_globs.len(),
            self.exclude_globs.join(", ")
        );
        let _ = writeln!(out);

        let _ = writeln!(out, "--- 1. Host & Worker Budgets ---");
        let _ = writeln!(out, "  PID {pid:<8}  Tree RSS: {rss:<22}  CPU: {cpu}");
        let _ = writeln!(
            out,
            "  Open Tabs: {}   Warm Workspaces: {}   Active Search Workers: {}",
            self.open_tabs, self.warm_workspaces, self.search_workers
        );
        if let Some(acp_pid) = self.acp_pid {
            let (_, acp_rss, acp_cpu) = table.tree_stats(acp_pid);
            let _ = writeln!(
                out,
                "  ACP Agent   PID {acp_pid:<8}  Tree RSS: {acp_rss:<22}  CPU: {acp_cpu}"
            );
        }
        let _ = writeln!(out);

        let _ = writeln!(
            out,
            "--- 2. Language Servers (LSP) [{} running · budget {} MiB] ---",
            self.lsp_servers.len(),
            self.lsp_max_rss_mb
        );
        if self.lsp_servers.is_empty() {
            let _ = writeln!(
                out,
                "  (0 language servers running — zero external server RAM)"
            );
        } else {
            for running in &self.lsp_servers {
                let (pid_label, rss_label, cpu_label) = match running.pid {
                    Some(spid) => {
                        let (_, srss, scpu) = table.tree_stats(spid);
                        (spid.to_string(), srss, scpu)
                    }
                    None => ("—".into(), "—".into(), "—".into()),
                };
                let _ = writeln!(
                    out,
                    "  • {:<18}  PID: {pid_label:<8}  Tree RSS: {rss_label:<22}  CPU: {cpu_label}  open_docs: {}  gen: {}",
                    running.id, running.open_docs, running.generation
                );
            }
        }
        let _ = writeln!(out);
        self.write_plugin_and_terminal_sections(&mut out, &table, pid);
        out
    }

    fn write_plugin_and_terminal_sections(
        &self,
        out: &mut String,
        table: &ProcTable,
        self_pid: u32,
    ) {
        let enabled_plugins = self.plugins.iter().filter(|p| p.enabled).count();
        let wasm_workers = self
            .plugins
            .iter()
            .filter(|p| p.mode == "WASM worker (live)")
            .count();
        let cap_status = if enabled_plugins > RECOMMENDED_MAX_PLUGINS {
            format!(
                "OVER CAP ({enabled_plugins} > {RECOMMENDED_MAX_PLUGINS} recommended — consider splitting into Stack Profiles!)"
            )
        } else {
            format!("OK ({enabled_plugins} / {RECOMMENDED_MAX_PLUGINS} recommended cap)")
        };
        let _ = writeln!(
            out,
            "--- 3. Extensions / Plugins [{enabled_plugins} enabled, {wasm_workers} live WASM workers] · {cap_status} ---"
        );
        if self.plugins.is_empty() {
            let _ = writeln!(out, "  (0 plugins installed)");
        } else {
            for p in &self.plugins {
                let _ = writeln!(
                    out,
                    "  • {:<24}  enabled: {:<5}  runtime: {:<23}  rejected_jobs: {}",
                    p.id, p.enabled, p.mode, p.rejected
                );
            }
        }
        let _ = writeln!(out);

        let daemon_sessions = crate::terminal::daemon::list_sessions(&self.home);
        let daemon_pid = daemon_sessions
            .first()
            .and_then(|s| table.parent_of.get(&s.shell_pid).copied())
            .or_else(|| {
                self.terminals
                    .iter()
                    .filter_map(|t| t.shell_pid)
                    .find_map(|spid| {
                        table
                            .parent_of
                            .get(&spid)
                            .copied()
                            .filter(|&p| p != self_pid)
                    })
            });
        let _ = writeln!(
            out,
            "--- 4. Integrated Terminal Sessions [{} open · {} hosted by daemon] ---",
            self.terminals.len(),
            daemon_sessions.len()
        );
        if let Some(dpid) = daemon_pid {
            let (_, drss, dcpu) = table.tree_stats(dpid);
            let _ = writeln!(
                out,
                "  PTY Daemon  PID {dpid:<8}  Tree RSS: {drss:<22}  CPU: {dcpu}"
            );
        }
        if self.terminals.is_empty() {
            let _ = writeln!(out, "  (0 terminal tabs open)");
        } else {
            for term in &self.terminals {
                match term.shell_pid {
                    Some(pid) => {
                        let (_, rss, cpu) = table.tree_stats(pid);
                        let _ = writeln!(
                            out,
                            "  • [{}] {:<20}  PID: {pid:<8}  Tree RSS: {rss:<22}  CPU: {cpu}",
                            term.id, term.title
                        );
                    }
                    None => {
                        let _ = writeln!(out, "  • [{}] {}", term.id, term.title);
                    }
                }
            }
        }
    }
}
