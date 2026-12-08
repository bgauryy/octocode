//! `Developer: Open Process Explorer` (`Action::OpenProcessExplorer`) and `lsp_max_rss_mb`
//! child-tree memory budget monitor.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::process::Command;
use std::time::{Duration, Instant};

use tiny_config::RECOMMENDED_MAX_PLUGINS;
use tiny_notify::{Level, Notification, Source};

use super::App;
use super::msg::Msg;
use super::tabs::Tab;
use crate::shell::notify_view::NeverChoices;

/// How often language-server memory is checked.
const RSS_CHECK_EVERY: Duration = Duration::from_secs(30);

struct ProcTable {
    rss_kib: HashMap<u32, u64>,
    cpu_time: HashMap<u32, String>,
    children: HashMap<u32, Vec<u32>>,
}

impl ProcTable {
    fn snapshot() -> Self {
        let mut table = Self {
            rss_kib: HashMap::new(),
            cpu_time: HashMap::new(),
            children: HashMap::new(),
        };
        if !cfg!(unix) {
            return table;
        }
        let Ok(out) = Command::new("ps")
            .args(["-eo", "pid=,ppid=,rss=,time="])
            .output()
        else {
            return table;
        };
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let mut it = line.split_whitespace();
            let (Some(child_raw), Some(parent_raw), Some(rss_raw)) =
                (it.next(), it.next(), it.next())
            else {
                continue;
            };
            let (Ok(child_id), Ok(parent_id), Ok(rss)) =
                (child_raw.parse(), parent_raw.parse(), rss_raw.parse())
            else {
                continue;
            };
            let cpu = it.next().unwrap_or("—").to_owned();
            table.rss_kib.insert(child_id, rss);
            table.cpu_time.insert(child_id, cpu);
            table.children.entry(parent_id).or_default().push(child_id);
        }
        table
    }

    fn tree_stats(&self, root_pid: u32) -> (u64, String, String) {
        if !self.rss_kib.contains_key(&root_pid) {
            return (0, "—".into(), "—".into());
        }
        let mut total_kib = 0u64;
        let mut stack = vec![root_pid];
        let mut seen = std::collections::HashSet::new();
        while let Some(pid) = stack.pop() {
            if !seen.insert(pid) {
                continue;
            }
            total_kib = total_kib.saturating_add(self.rss_kib.get(&pid).copied().unwrap_or(0));
            if let Some(kids) = self.children.get(&pid) {
                stack.extend(kids.iter().copied());
            }
        }
        let rss_fmt = format!(
            "{}.{} MiB ({total_kib} KiB)",
            total_kib / 1024,
            (total_kib % 1024) * 10 / 1024
        );
        let cpu = self
            .cpu_time
            .get(&root_pid)
            .cloned()
            .unwrap_or_else(|| "—".into());
        (total_kib, rss_fmt, cpu)
    }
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

    /// Checks running language-server process trees against `config.lsp_max_rss_mb` every
    /// [`RSS_CHECK_EVERY`]: `ps` runs on a worker, and each server generation warns once.
    pub(crate) fn check_lsp_rss_budget(&mut self) {
        if self.lsp.running.is_empty() || !cfg!(unix) {
            return;
        }
        if self
            .lsp
            .rss_checked
            .is_some_and(|at| at.elapsed() < RSS_CHECK_EVERY)
        {
            return;
        }
        self.lsp.rss_checked = Some(Instant::now());
        let ceiling_kib = u64::try_from(self.config.lsp_max_rss_mb)
            .unwrap_or(4096)
            .saturating_mul(1024);
        let watched: Vec<(u64, String, u32)> = self
            .lsp
            .running
            .iter()
            .filter(|(_, r)| !self.lsp.rss_warned_generations.contains(&r.generation))
            .filter_map(|(id, r)| Some((r.generation, id.to_string(), r.pid?)))
            .collect();
        if watched.is_empty() {
            return;
        }
        self.spawn(move || {
            let table = ProcTable::snapshot();
            let alerts = watched
                .into_iter()
                .filter_map(|(generation, name, pid)| {
                    let (tree_kib, _, _) = table.tree_stats(pid);
                    (tree_kib > ceiling_kib).then_some((generation, name, tree_kib / 1024))
                })
                .collect();
            Msg::LspRss(alerts)
        });
    }

    /// Warns about each server whose process tree is above `lsp_max_rss_mb`.
    pub(crate) fn on_lsp_rss(&mut self, alerts: Vec<(u64, String, u64)>) {
        for (generation, name, tree_mib) in alerts {
            if !self.lsp.rss_warned_generations.insert(generation) {
                continue;
            }
            let note = Notification::new(
                format!("lsp.rss.{generation}"),
                format!(
                    "{name} process tree is using {tree_mib} MiB (above lsp_max_rss_mb = {} MiB)",
                    self.config.lsp_max_rss_mb
                ),
                Level::Warning,
                Source::Lsp,
            );
            let never = NeverChoices(self.store.as_deref());
            self.notifications.center.post(note, &never);
        }
    }

    pub(crate) fn build_process_report(&self) -> String {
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
            self.config.exclude_globs.len(),
            self.config.exclude_globs.join(", ")
        );
        let _ = writeln!(out);

        let _ = writeln!(out, "--- 1. Host & Worker Budgets ---");
        let _ = writeln!(out, "  PID {pid:<8}  Tree RSS: {rss:<22}  CPU: {cpu}");
        let _ = writeln!(
            out,
            "  Open Tabs: {}   Warm Workspaces: {}   Active Search Workers: {}",
            self.tabs.len(),
            self.parked_workspaces.len(),
            tiny_search::active_workers()
        );
        if let Some(acp_client) = &self.agent.acp.client {
            let acp_pid = acp_client.pid();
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
            self.lsp.running.len(),
            self.config.lsp_max_rss_mb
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
                let (pid_label, rss_label, cpu_label) = match running.pid {
                    Some(spid) => {
                        let (_, srss, scpu) = table.tree_stats(spid);
                        (spid.to_string(), srss, scpu)
                    }
                    None => ("—".into(), "—".into(), "—".into()),
                };
                let _ = writeln!(
                    out,
                    "  • {:<18}  PID: {pid_label:<8}  Tree RSS: {rss_label:<22}  CPU: {cpu_label}  open_docs: {docs}  gen: {}",
                    server_id, running.generation
                );
            }
        }
        let _ = writeln!(out);
        self.write_plugin_and_terminal_sections(&mut out, &table);
        out
    }

    fn write_plugin_and_terminal_sections(&self, out: &mut String, table: &ProcTable) {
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
                match term.terminal.shell_pid() {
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
