//! `Developer: Open Process Explorer` (`Action::OpenProcessExplorer`).
//! Inspects live RSS/CPU of the editor process, running LSP servers, WASM plugin workers,
//! terminal sessions, search walk threads, active stack profile, and the 3-to-5 extension cap.

use std::fmt::Write as _;
use std::process::Command;

use tiny_config::RECOMMENDED_MAX_PLUGINS;

use super::App;
use super::tabs::Tab;

fn query_pid_stats(pid: u32) -> (String, String) {
    if !cfg!(unix) {
        return ("—".into(), "—".into());
    }
    let Ok(out) = Command::new("ps")
        .args(["-o", "rss=,time=", "-p", &pid.to_string()])
        .output()
    else {
        return ("—".into(), "—".into());
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut parts = text.split_whitespace();
    let rss_kb = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .map_or_else(
            || "—".into(),
            |kb| format!("{}.{} MiB ({kb} KiB)", kb / 1024, (kb % 1024) * 10 / 1024),
        );
    let cpu = parts.next().unwrap_or("—").to_owned();
    (rss_kb, cpu)
}

impl App {
    pub(crate) fn open_process_explorer(&mut self) {
        let report = self.build_process_report();
        let title = "Process Explorer".to_owned();
        if let Some(idx) = self
            .tabs
            .iter()
            .position(|t| matches!(t, Tab::Output { title: t_title, .. } if t_title == &title))
        {
            self.tabs[idx] = Tab::Output {
                title,
                text: report,
            };
            self.active_tab = idx;
        } else {
            self.open_tab(Tab::Output {
                title,
                text: report,
            });
        }
    }

    pub(crate) fn build_process_report(&self) -> String {
        let mut out = String::with_capacity(2048);
        let pid = std::process::id();
        let (rss, cpu) = query_pid_stats(pid);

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
            self.config.exclude_globs.len(),
            self.config.exclude_globs.join(", ")
        );
        let _ = writeln!(out);

        let _ = writeln!(out, "--- 1. Host & Worker Budgets ---");
        let _ = writeln!(out, "  PID {pid:<8}  RSS: {rss:<22}  CPU: {cpu}");
        let _ = writeln!(
            out,
            "  Open Tabs: {}   Warm Workspaces: {}   Active Search Workers: {}",
            self.tabs.len(),
            self.parked_workspaces.len(),
            tiny_search::active_workers()
        );
        let _ = writeln!(out);

        let _ = writeln!(
            out,
            "--- 2. Language Servers (LSP) [{} running] ---",
            self.lsp.running.len()
        );
        if self.lsp.running.is_empty() {
            let _ = writeln!(
                out,
                "  (0 language servers running — zero external server RAM)"
            );
        } else {
            for (server_id, running) in &self.lsp.running {
                let docs = self
                    .lsp
                    .documents
                    .values()
                    .filter(|id| *id == server_id)
                    .count();
                let _ = writeln!(
                    out,
                    "  • {:<18}  cmd: `{}`   open_docs: {docs}   gen: {}",
                    server_id,
                    server_id.command(),
                    running.generation
                );
            }
        }
        let _ = writeln!(out);
        self.write_plugin_and_terminal_sections(&mut out);
        out
    }

    fn write_plugin_and_terminal_sections(&self, out: &mut String) {
        let enabled_plugins = self.plugins.iter().filter(|p| p.is_enabled()).count();
        let wasm_workers = self.plugins.iter().filter(|p| p.worker.is_some()).count();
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
                let mode = if p.worker.is_some() {
                    "WASM worker (live)"
                } else if p.has_wasm {
                    "WASM (lazy/idle)"
                } else {
                    "declarative (0-process)"
                };
                let _ = writeln!(
                    out,
                    "  • {:<24}  enabled: {:<5}  runtime: {:<23}  rejected_jobs: {}",
                    p.id,
                    p.is_enabled(),
                    mode,
                    p.rejected
                );
            }
        }
        let _ = writeln!(out);

        let _ = writeln!(
            out,
            "--- 4. Integrated Terminal Sessions [{} open] ---",
            self.terminals.len()
        );
        if self.terminals.is_empty() {
            let _ = writeln!(out, "  (0 terminal tabs open)");
        } else {
            for term in &self.terminals {
                let _ = writeln!(out, "  • [{}] {}", term.id, term.title);
            }
        }
    }
}
