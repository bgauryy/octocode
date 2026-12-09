//! Live desktop resource benchmark (`TINYEDITOR_SMOKE_ACTION=resource-cycles:<cycles>`):
//! runs repeated open/edit/search/abandon/close cycles and reports settled RSS, live search
//! workers, child PIDs, and persistent vs orphaned daemon terminal sessions.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{Context, Id};

use crate::app::App;
use crate::app::tabs::Tab;
use crate::shell::smoke::set_bench_busy;

enum CycleStep {
    OpenFiles,
    WaitOpened(u8),
    HoldWork(u8),
    Settle(u8),
}

struct ResourceBench {
    total_cycles: usize,
    cycle: usize,
    step: CycleStep,
    sample_files: Vec<PathBuf>,
    big_file: PathBuf,
    reaped_total: Vec<u64>,
}

fn resource_id() -> Id {
    Id::unique("smoke-resource-cycles")
}

impl App {
    pub(in crate::app) fn start_resource_cycles(&mut self, cycles: usize) {
        let mut sample_files: Vec<PathBuf> = tiny_core::search::files(&self.root)
            .unwrap_or_default()
            .into_iter()
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| matches!(e, "rs" | "c" | "h" | "md" | "txt"))
            })
            .take(12)
            .map(|rel| self.root.join(rel))
            .collect();
        let big_file = self.root.join("_resource_cycle_buffer.txt");
        let big_seed =
            "0123456789abcdef_resource_line_payload_for_history_park_check\n".repeat(24_000);
        let _ = std::fs::write(&big_file, &big_seed);
        sample_files.push(big_file.clone());
        self.save_session(true);
        let reaped0 = spawn_and_reap_demo_orphan(&self.home, self.store.as_deref(), true);

        let bench = Arc::new(Mutex::new(ResourceBench {
            total_cycles: cycles.max(2),
            cycle: 1,
            step: CycleStep::OpenFiles,
            sample_files,
            big_file,
            reaped_total: reaped0,
        }));
        super::bench::SCRIPTED_BENCH_ACTIVE.store(true, std::sync::atomic::Ordering::Relaxed);
        self.ctx.data_mut(|d| d.insert_temp(resource_id(), bench));
        set_bench_busy(&self.ctx, true);
    }

    pub(super) fn tick_resource_cycles(&mut self, ctx: &Context) {
        let Some(bench_arc) = ctx.data(|d| d.get_temp::<Arc<Mutex<ResourceBench>>>(resource_id()))
        else {
            return;
        };
        let mut b = bench_arc
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match b.step {
            CycleStep::OpenFiles => {
                for path in b.sample_files.clone() {
                    self.open_file_at(&path, None, true);
                }
                b.step = CycleStep::WaitOpened(10);
            }
            CycleStep::WaitOpened(left) if left > 0 => b.step = CycleStep::WaitOpened(left - 1),
            CycleStep::WaitOpened(_) => {
                if let Some(idx) = self
                    .tabs
                    .iter()
                    .position(|t| t.path() == Some(b.big_file.as_path()))
                    && let Tab::Editor(ed) = &mut self.tabs[idx]
                {
                    let _ = writeln!(ed.text, "// cycle {}", b.cycle);
                    ed.typed(Instant::now());
                    let _ = self.save_tab(idx, true);
                }
                self.search_for("compute_step".to_owned());
                b.step = CycleStep::HoldWork(4);
            }
            CycleStep::HoldWork(left) if left > 0 => b.step = CycleStep::HoldWork(left - 1),
            CycleStep::HoldWork(_) => {
                self.search.clear_and_shrink();
                while !self.tabs.is_empty() {
                    self.close_tab(self.tabs.len() - 1);
                }
                self.tabs.shrink_to_fit();
                let reaped = spawn_and_reap_demo_orphan(&self.home, self.store.as_deref(), false);
                b.reaped_total.extend(reaped);
                b.step = CycleStep::Settle(8);
            }
            CycleStep::Settle(left) if left > 0 => {
                std::thread::sleep(Duration::from_millis(8));
                b.step = CycleStep::Settle(left - 1);
            }
            CycleStep::Settle(_) => {
                log_resource_cycle(self, b.cycle, b.total_cycles, &b.reaped_total);
                if b.cycle >= b.total_cycles {
                    let _ = std::fs::remove_file(&b.big_file);
                    drop(b);
                    ctx.data_mut(|d| d.remove::<Arc<Mutex<ResourceBench>>>(resource_id()));
                    set_bench_busy(ctx, false);
                } else {
                    b.cycle += 1;
                    b.step = CycleStep::OpenFiles;
                }
            }
        }
    }
}

#[cfg(unix)]
fn spawn_and_reap_demo_orphan(
    home: &std::path::Path,
    store: Option<&tiny_core::config::Store>,
    spawn_orphan: bool,
) -> Vec<u64> {
    if spawn_orphan && let Some(stream) = crate::terminal::daemon::try_connect(home) {
        let spec = crate::terminal::daemon::SpawnSpec {
            cwd: std::env::temp_dir(),
            program: "/bin/sh".to_owned(),
            args: Vec::new(),
            env: Vec::new(),
            cols: 80,
            lines: 24,
            cell_width: 8,
            cell_height: 16,
        };
        if let Ok(mut orphan) = crate::terminal::daemon::spawn_via_socket(stream, &spec) {
            orphan.writer.detach();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let persisted = store
        .and_then(|s| s.all_persisted_terminal_ids().ok())
        .unwrap_or_default();
    crate::terminal::daemon::reap_orphaned_sessions(home, &persisted)
}

#[cfg(not(unix))]
fn spawn_and_reap_demo_orphan(
    _home: &std::path::Path,
    _store: Option<&tiny_core::config::Store>,
    _spawn_orphan: bool,
) -> Vec<u64> {
    Vec::new()
}

#[expect(
    clippy::print_stderr,
    reason = "resource-cycles benchmark reports settled RSS, workers, PIDs and session IDs on stderr"
)]
fn log_resource_cycle(app: &App, cycle: usize, total: usize, reaped: &[u64]) {
    let pid = std::process::id();
    let rss_kib = Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u64>()
                .ok()
        })
        .unwrap_or(0);
    let children: Vec<u32> = Command::new("pgrep")
        .args(["-P", &pid.to_string()])
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .filter_map(|s| s.parse().ok())
                .collect()
        })
        .unwrap_or_default();
    let term_ids: Vec<u64> = app
        .terminals
        .iter()
        .filter_map(|t| t.terminal.daemon_id())
        .collect();
    #[cfg(unix)]
    let daemon_sessions: Vec<String> = crate::terminal::daemon::list_sessions(&app.home)
        .into_iter()
        .map(|s| format!("id={}:pid={}:attached={}", s.id, s.shell_pid, s.attached))
        .collect();
    #[cfg(not(unix))]
    let daemon_sessions: Vec<String> = Vec::new();
    eprintln!(
        "tinyeditor: resource-cycle cycle={cycle}/{total} settled_rss_kib={rss_kib} open_tabs={} closed_histories={} \
         live_search_workers={} lsp_open_docs={} child_pids={children:?} persistent_terminal_ids={term_ids:?} \
         daemon_sessions={daemon_sessions:?} reaped_orphan_ids={reaped:?}",
        app.tabs.len(),
        app.closed_histories.len(),
        tiny_core::search::active_workers(),
        app.lsp.documents.len(),
    );
}
