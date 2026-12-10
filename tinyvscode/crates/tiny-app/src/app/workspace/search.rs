//! Workspace search snapshots open buffers and shares one display limit across roots.
use crate::app::{App, Msg};
use eframe::egui::Context;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, atomic::AtomicU64, mpsc::Sender},
    time::Instant,
};
use tiny_core::search::Query;

struct SearchWork {
    roots: Vec<(String, PathBuf)>,
    query: Query,
    snapshots: BTreeMap<PathBuf, String>,
    generation: u64,
    wanted: Arc<AtomicU64>,
    multi_root: bool,
    tx: Sender<Msg>,
    ctx: Context,
}

impl App {
    /// Runs text search across single-root or multi-root workspaces.
    pub(crate) fn start_workspace_search(&mut self) {
        if self.workspace_spec.is_empty() {
            return;
        }
        self.search.query.exclude_globs = self.config.exclude_globs.clone();
        let query = self.search.effective_query();
        let (generation, wanted) = self.search.prepare_external_run();
        if query.text.is_empty() {
            return;
        }
        let multi_root = !self.extra_roots.is_empty();
        let snapshots = self
            .tabs
            .iter()
            .filter_map(|tab| match tab {
                crate::app::tabs::Tab::Editor(editor) => {
                    Some((editor.path.clone(), editor.text.clone()))
                }
                _ => None,
            })
            .collect();
        let roots: Vec<(String, PathBuf)> = self
            .all_workspace_roots()
            .into_iter()
            .map(|(path, name, _)| (name, path))
            .collect();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            run(SearchWork {
                roots,
                query,
                snapshots,
                generation,
                wanted,
                multi_root,
                tx,
                ctx,
            });
        });
    }
}

fn run(work: SearchWork) {
    let SearchWork {
        roots,
        query,
        snapshots,
        generation,
        wanted,
        multi_root,
        tx,
        ctx,
    } = work;
    let started = Instant::now();
    let mut total_matches = 0usize;
    let more = std::cell::Cell::new(false);
    let mut cancelled = false;
    for (prefix, root_path) in roots {
        if more.get() {
            break;
        }
        if wanted.load(std::sync::atomic::Ordering::Relaxed) != generation {
            cancelled = true;
            break;
        }
        let tx_batch = tx.clone();
        let ctx_batch = ctx.clone();
        let pref = PathBuf::from(&prefix);
        let wanted_root = Arc::clone(&wanted);
        let res = tiny_core::search::search_overlaid(
            &root_path,
            &query,
            &snapshots,
            &|| more.get() || wanted_root.load(std::sync::atomic::Ordering::Relaxed) != generation,
            &mut |mut batch| {
                let room = tiny_core::search::MAX_MATCHES - total_matches;
                if batch.len() > room {
                    batch.truncate(room);
                    more.set(true);
                }
                total_matches += batch.len();
                if multi_root {
                    for m in &mut batch {
                        m.path = pref.join(&m.path);
                    }
                }
                let _ = tx_batch.send(Msg::SearchBatch(generation, batch));
                ctx_batch.request_repaint();
            },
        );
        match res {
            Ok(sum) => {
                more.set(more.get() || sum.more);
                cancelled |= sum.cancelled && !more.get();
            }
            Err(err) => {
                let _ = tx.send(Msg::SearchDone {
                    generation,
                    result: Err(err),
                    took: started.elapsed(),
                });
                ctx.request_repaint();
                return;
            }
        }
    }
    let _ = tx.send(Msg::SearchDone {
        generation,
        result: Ok(tiny_core::search::Summary {
            matches: total_matches,
            more: more.get(),
            cancelled,
        }),
        took: started.elapsed(),
    });
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_share_one_cap_and_report_overflow_without_user_cancellation() {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../.octocode/tmp/tiny-leftovers");
        std::fs::create_dir_all(&base).unwrap();
        let dir = tempfile::tempdir_in(base).unwrap();
        let mut roots = Vec::new();
        for name in ["first", "second"] {
            let root = dir.path().join(name);
            std::fs::create_dir(&root).unwrap();
            std::fs::write(
                root.join("file.rs"),
                "needle\n".repeat(tiny_core::search::MAX_MATCHES),
            )
            .unwrap();
            roots.push((name.to_owned(), root));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        run(SearchWork {
            roots,
            query: Query {
                text: "needle".to_owned(),
                ..Query::default()
            },
            snapshots: BTreeMap::new(),
            generation: 1,
            wanted: Arc::new(AtomicU64::new(1)),
            multi_root: true,
            tx,
            ctx: Context::default(),
        });
        let mut count = 0;
        let mut completed = false;
        for message in rx.try_iter() {
            match message {
                Msg::SearchBatch(_, batch) => {
                    count += batch.len();
                    assert!(batch.iter().all(|m| m.path.starts_with("first")));
                }
                Msg::SearchDone { result, .. } => {
                    let summary = result.unwrap();
                    assert_eq!(summary.matches, tiny_core::search::MAX_MATCHES);
                    assert!(summary.more);
                    assert!(!summary.cancelled);
                    completed = true;
                }
                _ => panic!("unexpected search message"),
            }
        }
        assert_eq!(count, tiny_core::search::MAX_MATCHES);
        assert!(completed);
    }
}
