//! Workspace prewarm: the servers a session's first `lspSearch` is likely to
//! need, started before any call names a file.
//!
//! A bounded walk of the workspace (ignore rules honored, default prunes)
//! counts source files per server: one representative file per directory
//! and extension is planned as [`schedule`](super::schedule) plans a lead's file, and the
//! files of that directory count toward its server. Per language family,
//! the server with the most files is warmed, families ranked by file count,
//! at most [`prewarm_capacity`]; a workspace with no supported file starts
//! nothing.
use super::{Cause, Gate, LspExecutionConfig, Planned, plan, prewarm_capacity, start, state};
use octocode_lsp::config::{LspDiscoveryOptions, detect_language_id_for_workspace};
use octocode_lsp::family::family_of;
use octocode_lsp::pool::LspClientPool;
use octocode_runtime_base::policy::path::PathPolicy;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Entry bound of the workspace walk. The walk only samples which
/// servers to warm, on a background worker nothing waits for, and starts at
/// most [`prewarm_capacity`]; no answer depends on it, so it has no
/// completion to wait for: a cut sample warms the servers of the files it
/// saw, and a missed server starts on its first call as without prewarm.
/// Bounding by walked entry count (instead of wall time) keeps that opt-in
/// heuristic (`OCTOCODE_LSP_PREWARM=all`) deterministic under CPU contention
/// without walking a huge repository in full at session start.
pub(super) const WALK_ENTRIES: usize = 20_000;
/// Directory and extension groups planned (each plan resolves a workspace
/// root and a server).
const PLANNED_GROUPS: usize = 256;

/// Start the language servers of the workspace at `root` in the background
/// (see the module docs). Nothing waits: the walk runs on a blocking
/// worker, and each start is a [`schedule`](super::schedule)-style warm.
pub fn schedule_workspace(
    handle: &tokio::runtime::Handle,
    pool: &Arc<LspClientPool>,
    paths: &PathPolicy,
    execution: &Arc<LspExecutionConfig>,
    root: &Path,
    starts: usize,
) {
    // A waiting or closed gate walks nothing.
    if state(execution).gate != Gate::Open {
        return;
    }
    let (runner, pool, paths, execution, root) = (
        handle.clone(),
        Arc::clone(pool),
        paths.clone(),
        Arc::clone(execution),
        root.to_path_buf(),
    );
    drop(handle.spawn_blocking(move || {
        for planned in workspace_plans(&root, &paths, &execution, starts) {
            start(&runner, pool.shared(), &execution, planned, Cause::Lead);
        }
    }));
}

/// The language family of a file's server: the family's first id, or the
/// language id itself (including custom `lsp-servers.json` entries).
fn family(file: &Path, root: &str, discovery: &LspDiscoveryOptions) -> Option<String> {
    let language = detect_language_id_for_workspace(&file.to_string_lossy(), root, discovery)?;
    Some(family_of(&language).map_or(language, |family| family[0].to_owned()))
}

/// The starts [`schedule_workspace`] makes for `root`, most files first,
/// at most `starts` (itself at most [`prewarm_capacity`]).
pub(super) fn workspace_plans(
    root: &Path,
    paths: &PathPolicy,
    execution: &LspExecutionConfig,
    starts: usize,
) -> Vec<Planned> {
    // (directory, extension) → (first file, file count), in walk order.
    let mut groups: BTreeMap<(PathBuf, String), (PathBuf, usize)> = BTreeMap::new();
    let walk = octocode_tools_shared::pruned_walk(root, [], paths.global_ignore())
        .sort_by_file_name(std::ffi::OsStr::cmp)
        .build();
    for (entries, entry) in walk.enumerate() {
        if entries >= WALK_ENTRIES {
            break;
        }
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let (Some(parent), Some(extension)) = (path.parent(), path.extension()) else {
            continue;
        };
        groups
            .entry((
                parent.to_path_buf(),
                extension.to_string_lossy().into_owned(),
            ))
            .or_insert_with(|| (path.to_path_buf(), 0))
            .1 += 1;
    }
    // family → server key → (files, representative plan).
    let discovery = execution.discovery_ref();
    let root_str = root.to_string_lossy();
    let mut servers: BTreeMap<String, BTreeMap<String, (usize, Planned)>> = BTreeMap::new();
    let planned = groups
        .into_values()
        .filter_map(|(file, count)| Some((family(&file, &root_str, discovery)?, file, count)))
        .take(PLANNED_GROUPS);
    for (family, file, count) in planned {
        let Some(planned) = plan(paths, execution, &file) else {
            continue;
        };
        servers
            .entry(family)
            .or_default()
            .entry(planned.key.clone())
            .or_insert((0, planned))
            .0 += count;
    }
    let mut best = servers
        .into_values()
        .filter_map(|keys| {
            let total = keys.values().map(|(count, _)| count).sum::<usize>();
            let (_, (_, planned)) = keys.into_iter().max_by_key(|(_, (count, _))| *count)?;
            Some((total, planned))
        })
        .collect::<Vec<_>>();
    best.sort_by(|(a, _), (b, _)| b.cmp(a));
    best.into_iter()
        .take(starts.min(prewarm_capacity()))
        .map(|(_, planned)| planned)
        .collect()
}

#[cfg(test)]
mod tests;
