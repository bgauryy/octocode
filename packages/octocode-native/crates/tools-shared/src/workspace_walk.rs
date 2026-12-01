//! Shared `Watch`-proven workspace directory snapshot (`Proven<WalkSnapshot>`),
//! eliminating redundant directory walks across `structureSearch`, `localSearch`,
//! `astSearch`, and `lspSearch`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(any(test, feature = "test-support"))]
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use octocode_engine::error::Result;
use octocode_engine::search::walk::{
    Prune, SnapshotStep, WalkSnapshot, external_ignore_inputs_with,
};
use octocode_engine::stamp::{Link, settle_clock};
use octocode_engine::types::IgnorePolicy;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::policy::prune;

use crate::page_memo::{
    PageMemo, Proven, Turn, Watch, directory_ignore_inputs_with, repository_markers,
};

/// Process-wide proven walk snapshots governed by `octocode_engine::memory::MEMORY`.
static SNAPSHOTS: PageMemo<Proven<WalkSnapshot>> = PageMemo::new();

#[cfg(any(test, feature = "test-support"))]
static PHYSICAL_WALKS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Count of physical OS directory walks executed at or under `root` in this process.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn physical_walks_under(root: &Path) -> usize {
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    PHYSICAL_WALKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|walked| walked.starts_with(&canonical) || canonical.starts_with(walked))
        .count()
}

fn note_physical_walk(root: &Path) {
    #[cfg(any(test, feature = "test-support"))]
    PHYSICAL_WALKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(root.to_path_buf());
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = root;
}

/// How [`obtain_snapshot`] satisfied a request.
#[derive(Clone, Debug)]
pub enum ObtainedSnapshot {
    /// Served from [`SNAPSHOTS`] after verifying its `Watch` proof (`0` `readdir`s).
    Replayed(Arc<WalkSnapshot>),
    /// Collected by a fresh parallel directory walk.
    Walked(Arc<WalkSnapshot>),
}

impl ObtainedSnapshot {
    #[must_use]
    pub fn as_arc(&self) -> &Arc<WalkSnapshot> {
        match self {
            Self::Replayed(arc) | Self::Walked(arc) => arc,
        }
    }

    #[must_use]
    pub fn into_arc(self) -> Arc<WalkSnapshot> {
        match self {
            Self::Replayed(arc) | Self::Walked(arc) => arc,
        }
    }

    #[must_use]
    pub fn was_replayed(&self) -> bool {
        matches!(self, Self::Replayed(_))
    }
}

/// Canonical cache key for a workspace walk snapshot.
#[must_use]
pub fn snapshot_key(
    root: &Path,
    paths: &PathPolicy,
    ignore: IgnorePolicy,
    default_excludes: bool,
    include_for_prune: &[String],
) -> String {
    let prune_names = prune::walk_names(default_excludes, include_for_prune);
    octocode_runtime_base::digest::json_sha256(&serde_json::json!([
        root.to_string_lossy(),
        paths.identity(),
        ignore.include_ignored,
        ignore.include_hidden,
        prune_names,
        format!("{:?}", paths.global_ignore()),
    ]))
}

/// Return a currently valid `Watch`-proven [`WalkSnapshot`] if one is held,
/// without starting a walk.
#[must_use]
pub fn current_snapshot(
    root: &Path,
    paths: &PathPolicy,
    ignore: IgnorePolicy,
    default_excludes: bool,
    include_for_prune: &[String],
) -> Option<Arc<WalkSnapshot>> {
    let key = snapshot_key(root, paths, ignore, default_excludes, include_for_prune);
    SNAPSHOTS.current(&key, "")
}

/// Obtain a `Watch`-proven [`WalkSnapshot`] for `root`, coalescing concurrent
/// callers on the same key via single-flight [`PageMemo::turn`].
///
/// # Errors
/// Returns an engine error if `root` does not exist, is not a directory, or
/// `stop` cancels the walk.
pub fn obtain_snapshot(
    root: &Path,
    paths: &PathPolicy,
    ignore: IgnorePolicy,
    default_excludes: bool,
    include_for_prune: &[String],
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<ObtainedSnapshot> {
    let key = snapshot_key(root, paths, ignore, default_excludes, include_for_prune);
    let started = settle_clock();
    loop {
        if let Some(kept) = SNAPSHOTS.current(&key, "") {
            return Ok(ObtainedSnapshot::Replayed(kept));
        }
        match SNAPSHOTS.turn(&key, &|| stop()) {
            Turn::Landed => {}
            Turn::Stopped => {
                let fresh = Arc::new(collect_once(
                    root,
                    paths,
                    ignore,
                    default_excludes,
                    include_for_prune,
                    stop,
                )?);
                return Ok(ObtainedSnapshot::Walked(fresh));
            }
            Turn::Lead(leading) => {
                let _lead_guard = leading;
                let fresh = Arc::new(collect_once(
                    root,
                    paths,
                    ignore,
                    default_excludes,
                    include_for_prune,
                    stop,
                )?);
                keep_snapshot(&key, root, paths, ignore, started, &fresh);
                return Ok(ObtainedSnapshot::Walked(fresh));
            }
        }
    }
}

fn collect_once(
    root: &Path,
    paths: &PathPolicy,
    ignore: IgnorePolicy,
    default_excludes: bool,
    include_for_prune: &[String],
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<WalkSnapshot> {
    note_physical_walk(root);
    let discovery = paths.discovery_walk();
    let global = paths.global_ignore();
    let defaults = default_excludes.then(|| {
        Prune::new(prune::walk_names(true, include_for_prune)).at_with(root, global.clone())
    });
    WalkSnapshot::collect(
        root,
        ignore,
        global,
        defaults,
        &|path, file_type| {
            discovery.permits_entry(path, file_type)
                && !prune::is_octocode_artifact(root, path, true)
        },
        stop,
    )
}

fn keep_snapshot(
    key: &str,
    root: &Path,
    paths: &PathPolicy,
    ignore: IgnorePolicy,
    started: SystemTime,
    snapshot: &Arc<WalkSnapshot>,
) {
    let global = paths.global_ignore();
    let discovery = paths.discovery_walk();
    let mut sources = snapshot.dirs().to_vec();
    let mut rules = if ignore.include_ignored {
        Vec::new()
    } else {
        external_ignore_inputs_with(root, global.clone())
    };
    if !ignore.include_ignored {
        for dir in snapshot.dirs() {
            let inputs = directory_ignore_inputs_with(dir, root, global.clone(), |ignore_file| {
                discovery.permits_entry(ignore_file, None)
            });
            if inputs.untracked {
                return;
            }
            sources.extend(inputs.files);
            rules.extend(inputs.external);
        }
    }
    let markers = if ignore.include_ignored {
        Vec::new()
    } else {
        repository_markers(root)
    };
    let Some(proof) = (Watch {
        root,
        sources: &sources,
        rules: &rules,
        markers: &markers,
    })
    .capture(Link::Follow, Some(started)) else {
        return;
    };
    let bytes = snapshot.heap_bytes() + proof.weight();
    SNAPSHOTS.put_proven(
        key.to_owned(),
        String::new(),
        bytes,
        proof,
        Arc::clone(snapshot),
    );
}

/// Filter a [`WalkSnapshot`]'s admitted regular files under `include` globs
/// and `paths`, returning `None` if `include` contains a malformed glob.
#[must_use]
pub fn files_from_snapshot(
    snapshot: &WalkSnapshot,
    include: &[String],
    paths: &PathPolicy,
) -> Option<Arc<[PathBuf]>> {
    let globs = octocode_engine::search::glob::compile(snapshot.root(), include, &[]).ok()?;
    let discovery = paths.discovery_walk();
    let mut files = Vec::new();
    let mut skip_deeper_than: Option<u32> = None;

    for step in snapshot.steps() {
        if let Some(cut) = skip_deeper_than {
            if step.depth() > cut {
                continue;
            }
            skip_deeper_than = None;
        }
        let SnapshotStep::Entry {
            rel_path,
            depth,
            file_type,
        } = step
        else {
            continue;
        };
        let path = snapshot.resolve(rel_path);
        let is_dir = file_type.is_some_and(|ft| ft.is_dir());
        let is_file = file_type.is_some_and(|ft| ft.is_file());
        if *depth > 0 && is_dir && !discovery.permits_entry(&path, *file_type) {
            skip_deeper_than = Some(*depth);
            continue;
        }
        if is_file && globs.includes(&path, false) && discovery.permits_entry(&path, *file_type) {
            files.push(path);
        }
    }
    Some(files.into())
}

/// Return admitted regular files matching `include` from an already-cached
/// `Watch`-proven [`WalkSnapshot`] when one holds for `(root, paths, include)`.
#[must_use]
pub fn current_files(
    root: &Path,
    include: &[String],
    paths: &PathPolicy,
) -> Option<Arc<[PathBuf]>> {
    let snapshot = current_snapshot(root, paths, IgnorePolicy::default(), true, include)?;
    files_from_snapshot(&snapshot, include, paths)
}

/// Obtain (replaying or walking) admitted regular files matching `include`
/// under `(root, paths)`.
#[must_use]
pub fn obtain_files(
    root: &Path,
    include: &[String],
    paths: &PathPolicy,
    stop: &(dyn Fn() -> bool + Sync),
) -> Option<Arc<[PathBuf]>> {
    let obtained =
        obtain_snapshot(root, paths, IgnorePolicy::default(), true, include, stop).ok()?;
    files_from_snapshot(obtained.as_arc(), include, paths)
}

#[cfg(test)]
mod tests;
