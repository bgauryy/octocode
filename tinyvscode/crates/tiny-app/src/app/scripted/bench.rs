//! Live desktop benchmark (`TINYEDITOR_SMOKE_ACTION=typing-load:<count>`): measures
//! keystroke-to-visible-frame latency while workspace search, continuous PTY output, and
//! language-server requests run concurrently.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) static SCRIPTED_BENCH_ACTIVE: AtomicBool = AtomicBool::new(false);

use eframe::egui::{self, Context, Id, RawInput};

use crate::app::App;
use crate::app::actions::{Action, BottomView};
use crate::app::tabs::Tab;
use crate::shell::smoke::set_bench_busy;

struct TypingLoad {
    target: usize,
    emitted: usize,
    ready: Option<(Instant, char)>,
    in_flight: Option<Instant>,
    prev_len: usize,
    latencies: Vec<Duration>,
    search_runs: usize,
    peak_workers: usize,
    lsp_suggests: usize,
    term_seq_start: u64,
    stop_pacer: bool,
}

fn typing_id() -> Id {
    Id::unique("smoke-typing-load")
}

impl App {
    pub(in crate::app) fn start_typing_load(&mut self, count: usize) {
        let count = count.max(10);
        self.show_terminal = true;
        self.bottom_view = BottomView::Terminal;
        let term_seq_start = self
            .terminals
            .get(self.active_terminal)
            .map_or(0, |tab| {
                tab.terminal.write(
                    b"i=0; while [ $i -lt 60000 ]; do printf 'pty-stream-%05d-0123456789abcdef\\n' $i; i=$((i+1)); done\r"
                        .to_vec(),
                );
                tab.terminal.output_seq()
            });

        let mut prev_len = 0usize;
        if let Some(Tab::Editor(editor)) = self.tabs.get_mut(self.active_tab) {
            prev_len = editor.text.len();
            let caret = editor
                .text
                .rfind("return ")
                .unwrap_or_else(|| editor.text.chars().count().saturating_sub(2));
            if let Some(widget) = editor.view.widget {
                self.ctx.memory_mut(|m| m.request_focus(widget));
                crate::editor::view::select(&self.ctx, widget, caret, caret);
            }
        }
        let _ = tiny_core::search::take_peak_workers();
        self.search_for("compute_step".to_owned());

        let shared = Arc::new(Mutex::new(TypingLoad {
            target: count,
            emitted: 0,
            ready: None,
            in_flight: None,
            prev_len,
            latencies: Vec::with_capacity(count),
            search_runs: 1,
            peak_workers: tiny_core::search::take_peak_workers(),
            lsp_suggests: 0,
            term_seq_start,
            stop_pacer: false,
        }));
        SCRIPTED_BENCH_ACTIVE.store(true, Ordering::Relaxed);
        self.ctx
            .data_mut(|d| d.insert_temp(typing_id(), Arc::clone(&shared)));
        set_bench_busy(&self.ctx, true);

        let wake = self.ctx.clone();
        std::thread::spawn(move || {
            let alphabet = b"abcdefghijklmnopqrstuvwxyz_0123456789";
            loop {
                std::thread::sleep(Duration::from_millis(20));
                let mut guard = shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if guard.stop_pacer || guard.emitted >= guard.target {
                    break;
                }
                if guard.ready.is_none() && guard.in_flight.is_none() {
                    let ch = char::from(alphabet[guard.emitted % alphabet.len()]);
                    guard.emitted += 1;
                    guard.ready = Some((Instant::now(), ch));
                    drop(guard);
                    wake.request_repaint();
                }
            }
        });
    }

    pub(in crate::app) fn inject_scripted_bench_input(ctx: &Context, raw_input: &mut RawInput) {
        if !SCRIPTED_BENCH_ACTIVE.load(Ordering::Relaxed) {
            return;
        }
        let Some(shared) = ctx.data(|d| d.get_temp::<Arc<Mutex<TypingLoad>>>(typing_id())) else {
            return;
        };
        let mut guard = shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((sent_at, ch)) = guard.ready.take() {
            guard.in_flight = Some(sent_at);
            raw_input.events.push(egui::Event::Text(ch.to_string()));
        }
    }

    pub(in crate::app) fn tick_scripted_benches(&mut self, ctx: &Context) {
        if !SCRIPTED_BENCH_ACTIVE.load(Ordering::Relaxed) {
            return;
        }
        self.tick_typing_load(ctx);
        self.tick_resource_cycles(ctx);
        self.tick_scroll_bench(ctx);
    }

    fn tick_typing_load(&mut self, ctx: &Context) {
        let Some(shared) = ctx.data(|d| d.get_temp::<Arc<Mutex<TypingLoad>>>(typing_id())) else {
            return;
        };
        let mut trigger_search = false;
        let mut trigger_suggest = false;
        let mut finished: Option<(Vec<Duration>, usize, usize, usize, u64)> = None;
        {
            let mut st = shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            st.peak_workers = st.peak_workers.max(tiny_core::search::take_peak_workers());
            let cur_len = match self.tabs.get(self.active_tab) {
                Some(Tab::Editor(ed)) => ed.text.len(),
                _ => st.prev_len,
            };
            if cur_len != st.prev_len {
                st.prev_len = cur_len;
                if let Some(sent_at) = st.in_flight.take() {
                    st.latencies.push(sent_at.elapsed());
                    let done = st.latencies.len();
                    if done % 12 == 0 && done < st.target {
                        st.search_runs += 1;
                        trigger_search = true;
                    }
                    if done % 15 == 0 && done < st.target {
                        st.lsp_suggests += 1;
                        trigger_suggest = true;
                    }
                }
            }
            if st.latencies.len() >= st.target {
                st.stop_pacer = true;
                finished = Some((
                    std::mem::take(&mut st.latencies),
                    st.search_runs,
                    st.peak_workers,
                    st.lsp_suggests,
                    st.term_seq_start,
                ));
            }
        }
        if trigger_search {
            self.search_for("compute_step".to_owned());
        }
        if trigger_suggest {
            self.actions.push(Action::TriggerSuggest);
        }
        if let Some((mut latencies, search_runs, peak_workers, lsp_suggests, seq0)) = finished {
            if let Some(tab) = self.terminals.get(self.active_terminal) {
                tab.terminal.write(b"\x03\r".to_vec());
            }
            report_typing_load(
                self,
                &mut latencies,
                search_runs,
                peak_workers,
                lsp_suggests,
                seq0,
            );
            ctx.data_mut(|d| d.remove::<Arc<Mutex<TypingLoad>>>(typing_id()));
            set_bench_busy(ctx, false);
        }
    }
}

#[expect(
    clippy::print_stderr,
    reason = "typing-load benchmark reports latency percentiles and workload on stderr"
)]
fn report_typing_load(
    app: &App,
    latencies: &mut [Duration],
    search_runs: usize,
    peak_workers: usize,
    lsp_suggests: usize,
    seq0: u64,
) {
    latencies.sort_unstable();
    let n = latencies.len().max(1);
    let median_ms = latencies[n / 2].as_secs_f64() * 1000.0;
    let p95_idx = (n * 95).div_ceil(100).saturating_sub(1).min(n - 1);
    let p95_ms = latencies[p95_idx].as_secs_f64() * 1000.0;
    let slowest_ms = latencies[n - 1].as_secs_f64() * 1000.0;
    let term_chunks = app
        .terminals
        .get(app.active_terminal)
        .map_or(0, |t| t.terminal.output_seq().saturating_sub(seq0));
    let lsp_servers: Vec<String> = app.lsp.running.keys().map(ToString::to_string).collect();
    eprintln!(
        "tinyeditor: typing-under-load keystrokes={} median_ms={median_ms:.2} p95_ms={p95_ms:.2} slowest_ms={slowest_ms:.2} \
         workload={{search_runs={search_runs}, peak_search_workers={peak_workers}, search_matches={}, terminal_chunks={term_chunks}, lsp_servers={lsp_servers:?}, lsp_suggests={lsp_suggests}}}",
        latencies.len(),
        app.search.match_count(),
    );
}
