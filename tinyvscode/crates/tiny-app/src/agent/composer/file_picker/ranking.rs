//! One file ranking at a time for the focused composer of a window. While a scan runs,
//! later keystrokes replace the pending query. A replaced scan cannot publish its indices.
use std::sync::{Arc, Mutex, Weak};

use egui::{Context, Id};

use super::{RANKED, Ranked, rank};

struct Job {
    files: Arc<[String]>,
    query: String,
}

struct Search {
    files: Weak<[String]>,
    query: String,
    result: Option<Arc<Ranked>>,
}

impl Search {
    fn matches(&self, files: &Arc<[String]>, query: &str) -> bool {
        self.query == query && self.files.ptr_eq(&Arc::downgrade(files))
    }
}

#[derive(Default)]
struct Queue {
    current: Option<Search>,
    pending: Option<Job>,
    running: bool,
}

impl Queue {
    fn publish(&mut self, job: &Job, rows: Ranked) -> bool {
        if let Some(current) = &mut self.current
            && current.matches(&job.files, &job.query)
        {
            current.result = Some(Arc::new(rows));
            return true;
        }
        false
    }

    fn next(&mut self) -> Option<Job> {
        let job = self.pending.take();
        self.running = job.is_some();
        job
    }
}

fn queue(ctx: &Context) -> Arc<Mutex<Queue>> {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Arc<Mutex<Queue>>>(Id::NULL.with("composer-file-ranking"))
            .clone()
    })
}

pub(super) fn lookup(ctx: &Context, files: &Arc<[String]>, query: &str) -> Option<Arc<Ranked>> {
    let queue = queue(ctx);
    let mut state = queue.lock().expect("file ranking queue");
    if let Some(search) = &state.current
        && search.matches(files, query)
    {
        return search.result.clone();
    }
    // The empty query inspects only RANKED paths. Small workspaces keep synchronous Enter.
    let quick = files.len() <= RANKED || query.trim().is_empty();
    let ready = quick.then(|| Arc::new(rank(files, query)));
    state.current = Some(Search {
        files: Arc::downgrade(files),
        query: query.to_owned(),
        result: ready.clone(),
    });
    state.pending = if quick {
        None
    } else {
        Some(Job {
            files: Arc::clone(files),
            query: query.to_owned(),
        })
    };
    if !quick && !state.running {
        state.running = true;
        drop(state);
        let ctx = ctx.clone();
        std::thread::spawn(move || run(&queue, &ctx));
    }
    ready
}

fn run(queue: &Mutex<Queue>, ctx: &Context) {
    loop {
        let Some(job) = queue.lock().expect("file ranking queue").next() else {
            return;
        };
        let ranked = rank(&job.files, &job.query);
        if queue
            .lock()
            .expect("file ranking queue")
            .publish(&job, ranked)
        {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers};

    #[test]
    fn only_the_latest_query_and_snapshot_may_supply_a_row() {
        let ctx = Context::default();
        let files: Arc<[String]> = (0..=RANKED).map(|n| format!("src/one-{n}.rs")).collect();
        let replacement: Arc<[String]> = (0..=RANKED).map(|n| format!("lib/two-{n}.rs")).collect();
        let queue = queue(&ctx);
        // Drive the worker a step at a time so both stale completions are deterministic.
        queue.lock().unwrap().running = true;
        assert!(lookup(&ctx, &files, "one").is_none());
        let first = queue.lock().unwrap().next().unwrap();
        for query in ["t", "tw", "two"] {
            assert!(lookup(&ctx, &files, query).is_none());
        }
        assert!(!queue.lock().unwrap().publish(&first, Ranked::default()));
        let last = queue.lock().unwrap().next().unwrap();
        assert_eq!(last.query, "two");
        assert!(lookup(&ctx, &replacement, "two").is_none());
        assert!(!queue.lock().unwrap().publish(&last, Ranked::default()));
        run(&queue, &ctx);
        let result = lookup(&ctx, &replacement, "two").unwrap();
        assert_eq!(result.rows.len(), RANKED);
        assert!(result.rows.iter().all(|row| row.detail == "lib"));
        assert!(Arc::ptr_eq(
            &result,
            &lookup(&ctx, &replacement, "two").unwrap()
        ));
    }

    /// End-to-end timing fixture for the RFC. The listener wakes only when a worker has
    /// published its rows, so dispatch and completion can be measured independently.
    #[test]
    #[ignore = "200k-path file picker timing fixture; run explicitly with --ignored --nocapture"]
    fn large_workspace_search_dispatches_without_waiting_for_rows() {
        use std::time::{Duration, Instant};
        let ctx = Context::default();
        let (wake, ready) = std::sync::mpsc::channel();
        ctx.set_repaint_observer(move |_| {
            let _ = wake.send(());
        });
        let files: Arc<[String]> = (0..200_000)
            .map(|i| {
                format!(
                    "repos/svc-{}/crates/pkg-{}/src/module_{i}.rs",
                    i % 60,
                    i % 250
                )
            })
            .collect();
        let mut samples = Vec::new();
        for _ in 0..7 {
            for query in ["s", "mod", "inst", "m99"] {
                let start = Instant::now();
                assert!(lookup(&ctx, &files, query).is_none());
                let dispatch = start.elapsed();
                ready.recv_timeout(Duration::from_secs(30)).unwrap();
                let rows = lookup(&ctx, &files, query).expect("worker published before repaint");
                assert_eq!(rows.rows.is_empty(), query == "inst");
                samples.push(dispatch);
            }
        }
        samples.sort_unstable();
        eprintln!(
            "200k paths, 28 cold queries: median dispatch {:?}, max {:?}",
            samples[samples.len() / 2],
            samples.last().unwrap()
        );
    }

    #[test]
    fn a_pending_search_owns_enter_and_tab_and_escape_dismisses_it() {
        let ctx = Context::default();
        let files: Arc<[String]> = (0..=RANKED).map(|n| format!("src/{n}.rs")).collect();
        let id = Id::unique("pending-files");
        let mut draft = "@src".to_owned();
        queue(&ctx).lock().unwrap().running = true;
        for (key, modifiers) in [
            (Key::Enter, Modifiers::NONE),
            (Key::Tab, Modifiers::NONE),
            (Key::Enter, Modifiers::COMMAND),
            (Key::Escape, Modifiers::NONE),
        ] {
            let event = Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            };
            ctx.run_ui(
                egui::RawInput {
                    events: vec![event],
                    ..Default::default()
                },
                |ui| {
                    let open = super::super::keys(ui.ctx(), id, &mut draft, &files);
                    assert_eq!(open, key != Key::Escape);
                    assert_eq!(draft, "@src");
                    assert_eq!(
                        ui.input_mut(|i| tiny_ui::input::take_key(i, modifiers, key)),
                        modifiers == Modifiers::COMMAND
                    );
                },
            )
            .drop_without_applying_deltas();
        }
        run(&queue(&ctx), &ctx);
        assert!(!super::super::keys(&ctx, id, &mut draft, &files));
    }
}
