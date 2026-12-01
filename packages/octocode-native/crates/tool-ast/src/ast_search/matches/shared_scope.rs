//! What directory scans of one scope share (perf P14), backed by the unified
//! [`octocode_tools_shared::workspace_walk`] snapshot shared across all local tools.
//!
//! - The walk: the first scan of a scope collects (or reuses another local
//!   tool's) `Watch`-proven [`octocode_engine::types::WalkSnapshot`] and replays it through each
//!   query's own globs, depth, and admission ledger.
//! - The parse: scans of the scope running at once parse each source once
//!   ([`octocode_syntax::structural::TreeShare`]); a scan running alone keeps
//!   no tree.

use octocode_runtime_base::policy::path::PathPolicy;
use octocode_syntax::structural::{ScanShare, TreeShare, Walk};
use octocode_tools_shared::workspace_walk;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, Weak};

/// The tree share of each scope that scans run over now, by [`walk_key`].
static TREES: Mutex<std::collections::BTreeMap<String, Weak<TreeShare>>> =
    Mutex::new(std::collections::BTreeMap::new());

/// Key identifying the scope for concurrent AST parse sharing and walk caching.
pub(super) fn walk_key(
    paths: &PathPolicy,
    root: &Path,
    options: &octocode_syntax::structural::StructuralSearchFilesOptions,
) -> String {
    let default_excludes = options
        .default_exclude_dir
        .as_ref()
        .is_some_and(|names| !names.is_empty());
    workspace_walk::snapshot_key(
        root,
        paths,
        options.ignore,
        default_excludes,
        options.include.as_deref().unwrap_or_default(),
    )
}

/// `run` the scan of `root` using `options`, sharing [`octocode_engine::types::WalkSnapshot`]
/// across all local tools and [`TreeShare`] across concurrent AST rules.
pub(super) fn scan<T>(
    key: &str,
    (root, paths): (&Path, &PathPolicy),
    options: &octocode_syntax::structural::StructuralSearchFilesOptions,
    index_store: Option<&Arc<dyn octocode_engine::search::trigram_index::IndexPersistence>>,
    stop: &(dyn Fn() -> bool + Sync),
    run: impl FnOnce(ScanShare<'_>) -> T,
) -> T {
    let trees = live_trees(key);
    let _part = trees.join();
    if !root.is_dir() {
        #[cfg(test)]
        note(root, "walk");
        return run(ScanShare {
            walk: Walk::Fresh,
            trees: Some(&trees),
            index_store,
        });
    }
    let default_excludes = options
        .default_exclude_dir
        .as_ref()
        .is_some_and(|names| !names.is_empty());
    match workspace_walk::obtain_snapshot(
        root,
        paths,
        options.ignore,
        default_excludes,
        options.include.as_deref().unwrap_or_default(),
        stop,
    ) {
        Ok(obtained) => {
            #[cfg(test)]
            note(
                root,
                if obtained.was_replayed() {
                    "replay"
                } else {
                    "walk"
                },
            );
            run(ScanShare {
                walk: Walk::Snapshot(obtained.as_arc()),
                trees: Some(&trees),
                index_store,
            })
        }
        Err(_) => {
            #[cfg(test)]
            note(root, "walk");
            run(ScanShare {
                walk: Walk::Fresh,
                trees: Some(&trees),
                index_store,
            })
        }
    }
}

/// The tree share of the scans of `key` running now, or a new one.
fn live_trees(key: &str) -> Arc<TreeShare> {
    let mut live = TREES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(trees) = live.get(key).and_then(Weak::upgrade) {
        return trees;
    }
    live.retain(|_, trees| trees.strong_count() > 0);
    let trees = Arc::new(TreeShare::new());
    live.insert(key.to_owned(), Arc::downgrade(&trees));
    trees
}

/// How each directory scan walked, by root, for the tests that count walks.
#[cfg(test)]
pub(super) static WALKED: Mutex<Vec<(std::path::PathBuf, &'static str)>> = Mutex::new(Vec::new());

#[cfg(test)]
fn note(root: &Path, how: &'static str) {
    WALKED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push((root.to_path_buf(), how));
}

#[cfg(test)]
mod tests;
