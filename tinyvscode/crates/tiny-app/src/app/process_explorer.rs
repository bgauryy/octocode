//! `Developer: Open Process Explorer` (`Action::OpenProcessExplorer`) and `lsp_max_rss_mb`
//! child-tree memory budget monitor.

mod report;

use std::collections::HashMap;
use std::process::Command;
use std::time::{Duration, Instant};

use tiny_core::notify::{Level, Notification, Source};

use self::report::{LspSnap, PluginSnap, ReportInput, TermSnap};
use super::App;
use super::msg::Msg;
use super::tabs::Tab;
use crate::shell::notify_view::NeverChoices;

/// How often language-server memory is checked.
const RSS_CHECK_EVERY: Duration = Duration::from_secs(30);

#[cfg(test)]
std::thread_local! {
    static EXPLORER_THREAD_PS_SPAWNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn explorer_thread_ps_spawns() -> usize {
    EXPLORER_THREAD_PS_SPAWNS.with(std::cell::Cell::get)
}

pub(super) struct ProcTable {
    rss_kib: HashMap<u32, u64>,
    cpu_time: HashMap<u32, String>,
    pub(super) parent_of: HashMap<u32, u32>,
    children: HashMap<u32, Vec<u32>>,
}

impl ProcTable {
    pub(super) fn snapshot() -> Self {
        let mut table = Self {
            rss_kib: HashMap::new(),
            cpu_time: HashMap::new(),
            parent_of: HashMap::new(),
            children: HashMap::new(),
        };
        if !cfg!(unix) {
            return table;
        }
        #[cfg(test)]
        EXPLORER_THREAD_PS_SPAWNS.with(|c| c.set(c.get() + 1));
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
            table.parent_of.insert(child_id, parent_id);
            table.children.entry(parent_id).or_default().push(child_id);
        }
        table
    }

    pub(super) fn tree_stats(&self, root_pid: u32) -> (u64, String, String) {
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
    /// Captures lightweight UI metadata in `O(1)` and runs `ps` + daemon queries on a worker.
    pub(crate) fn open_process_explorer(&mut self) {
        let input = self.capture_process_input();
        self.spawn(move || Msg::ProcessExplorer(input.build_report()));
    }

    pub(crate) fn on_process_explorer_report(&mut self, report: String) {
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

    fn capture_process_input(&self) -> ReportInput {
        let lsp_servers = self
            .lsp
            .running
            .iter()
            .map(|(server_id, running)| LspSnap {
                id: server_id.to_string(),
                pid: running.pid,
                open_docs: self
                    .lsp
                    .documents
                    .values()
                    .filter(|id| *id == server_id)
                    .count(),
                generation: running.generation,
            })
            .collect();
        let plugins = self
            .plugins
            .iter()
            .map(|p| PluginSnap {
                id: p.id.clone(),
                enabled: p.is_enabled(),
                mode: if p.worker.is_some() {
                    "WASM worker (live)"
                } else if p.has_wasm {
                    "WASM (lazy/idle)"
                } else {
                    "declarative (0-process)"
                },
                rejected: p.rejected,
            })
            .collect();
        let terminals = self
            .terminals
            .iter()
            .map(|term| TermSnap {
                id: term.id,
                title: term.title.clone(),
                shell_pid: term.terminal.shell_pid(),
            })
            .collect();
        ReportInput {
            active_profile: self.active_profile.clone(),
            home: self.home.clone(),
            exclude_globs: self.config.exclude_globs.clone(),
            open_tabs: self.tabs.len(),
            warm_workspaces: self.parked_workspaces.len(),
            search_workers: tiny_core::search::active_workers(),
            acp_pid: self
                .agent
                .acp
                .client
                .as_ref()
                .map(tiny_core::agent::acp::AcpClient::pid),
            lsp_max_rss_mb: self.config.lsp_max_rss_mb,
            lsp_servers,
            plugins,
            terminals,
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
}

#[cfg(all(test, unix))]
mod tests {
    use super::explorer_thread_ps_spawns;
    use crate::app::{App, Tab};

    #[test]
    fn open_process_explorer_spawns_zero_ps_processes_on_ui_thread() {
        let tmp = tempfile::TempDir::new().unwrap();
        let ws = tmp.path().join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let mut app = App::for_test(tmp.path().join("home"), ws, true);
        let before = explorer_thread_ps_spawns();
        app.open_process_explorer();
        assert_eq!(
            explorer_thread_ps_spawns() - before,
            0,
            "open_process_explorer must not invoke `ps` on the UI thread"
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            app.receive();
            if app.tabs.iter().any(
                |t| matches!(t, Tab::Output { title, text } if title == "Process Explorer" && text.contains("Process Explorer")),
            ) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("Process Explorer report never arrived off-thread");
    }
}
