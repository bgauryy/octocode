//! Shared `Watch`-proven workspace directory snapshot (`Proven<WalkSnapshot>`),
//! eliminating redundant directory walks across `structureSearch`, `localSearch`,
//! `astSearch`, and `lspSearch`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(any(test, feature = "test-support"))]
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use octocode_engine::digest::HashWriter;
use octocode_engine::error::Result;
use octocode_engine::search::walk::{
    GlobalIgnore, Prune, SnapshotStep, WalkSnapshot, external_ignore_inputs_with,
};
use octocode_engine::stamp::{Link, Proof, SourceStamp, exists, settle_clock};
use octocode_engine::types::IgnorePolicy;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::policy::prune;

use crate::page_memo::{PageMemo, Proven, Turn, directory_ignore_inputs_with, repository_markers};

/// Maximum ancestor levels probed for zero-`readdir` subroot snapshot slicing.
const ANCESTOR_SLICE_DEPTH: usize = 32;

/// Process-wide proven walk snapshots governed by `octocode_engine::memory::MEMORY`.
static SNAPSHOTS: PageMemo<Proven<WalkSnapshot>> = PageMemo::reusable();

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

fn hash_bytes_framed(hasher: &mut HashWriter, bytes: &[u8]) {
    let len = bytes.len() as u64;
    hasher.update(len.to_le_bytes());
    hasher.update(bytes);
}

fn snapshot_key_parts(
    root: &Path,
    paths_id: &str,
    ignore: IgnorePolicy,
    prune_names: &[String],
    global_file: Option<&Path>,
    global_inputs: &[PathBuf],
) -> String {
    let mut hasher = HashWriter::default();
    hasher.update(b"octocode:workspace_walk:v2\0");
    hash_bytes_framed(&mut hasher, root.as_os_str().as_encoded_bytes());
    hash_bytes_framed(&mut hasher, paths_id.as_bytes());
    hasher.update([
        u8::from(ignore.include_ignored),
        u8::from(ignore.include_hidden),
    ]);
    hasher.update((prune_names.len() as u64).to_le_bytes());
    for name in prune_names {
        hash_bytes_framed(&mut hasher, name.as_bytes());
    }
    match global_file {
        Some(file) => {
            hasher.update([1u8]);
            hash_bytes_framed(&mut hasher, file.as_os_str().as_encoded_bytes());
        }
        None => hasher.update([0u8]),
    }
    hasher.update((global_inputs.len() as u64).to_le_bytes());
    for input in global_inputs {
        hash_bytes_framed(&mut hasher, input.as_os_str().as_encoded_bytes());
    }
    hex::encode(hasher.finalize())
}

struct KeyInputs {
    paths_id: String,
    prune_names: Vec<String>,
    global_file: Option<PathBuf>,
    global_inputs: Vec<PathBuf>,
}

impl KeyInputs {
    fn gather(paths: &PathPolicy, default_excludes: bool, include_for_prune: &[String]) -> Self {
        let global: GlobalIgnore = paths.global_ignore();
        let global_file = global.file();
        let global_inputs = global.inputs();
        Self {
            paths_id: paths.identity(),
            prune_names: prune::walk_names(default_excludes, include_for_prune),
            global_file,
            global_inputs,
        }
    }

    fn key_for(&self, root: &Path, ignore: IgnorePolicy) -> String {
        snapshot_key_parts(
            root,
            &self.paths_id,
            ignore,
            &self.prune_names,
            self.global_file.as_deref(),
            &self.global_inputs,
        )
    }
}

fn ancestor_sliced_snapshot(
    root: &Path,
    inputs: &KeyInputs,
    ignore: IgnorePolicy,
) -> Option<Arc<WalkSnapshot>> {
    for ancestor in root.ancestors().skip(1).take(ANCESTOR_SLICE_DEPTH) {
        if ancestor.as_os_str().is_empty() {
            break;
        }
        let anc_key = inputs.key_for(ancestor, ignore);
        if let Some(anc_snap) = SNAPSHOTS.current(&anc_key, "")
            && let Some(sliced) = anc_snap.slice_subroot(root)
        {
            return Some(Arc::new(sliced));
        }
    }
    None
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
    KeyInputs::gather(paths, default_excludes, include_for_prune).key_for(root, ignore)
}

/// Return a currently valid `Watch`-proven [`WalkSnapshot`] if one is held
/// (directly or via zero-`readdir` ancestor prefix slicing), without starting
/// a walk.
#[must_use]
pub fn current_snapshot(
    root: &Path,
    paths: &PathPolicy,
    ignore: IgnorePolicy,
    default_excludes: bool,
    include_for_prune: &[String],
) -> Option<Arc<WalkSnapshot>> {
    let inputs = KeyInputs::gather(paths, default_excludes, include_for_prune);
    let key = inputs.key_for(root, ignore);
    if let Some(direct) = SNAPSHOTS.current(&key, "") {
        return Some(direct);
    }
    ancestor_sliced_snapshot(root, &inputs, ignore)
}

/// Obtain a `Watch`-proven [`WalkSnapshot`] for `root`, coalescing concurrent
/// callers on the same key via single-flight [`PageMemo::turn`] and slicing
/// live ancestor snapshots with `0` `readdir`s when available.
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
    let inputs = KeyInputs::gather(paths, default_excludes, include_for_prune);
    let key = inputs.key_for(root, ignore);
    let started = settle_clock();
    loop {
        if let Some(kept) = SNAPSHOTS.current(&key, "") {
            return Ok(ObtainedSnapshot::Replayed(kept));
        }
        if let Some(sliced) = ancestor_sliced_snapshot(root, &inputs, ignore) {
            return Ok(ObtainedSnapshot::Replayed(sliced));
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

fn capture_newest_first_proof(
    root: &Path,
    sources: &[PathBuf],
    rules: &[PathBuf],
    markers: &[PathBuf],
    started: SystemTime,
) -> Option<Proof> {
    let mut watched = BTreeSet::<&Path>::new();
    watched.insert(root);
    for source in sources {
        if let Some(parent) = source.parent().filter(|parent| parent.starts_with(root)) {
            watched.insert(parent);
        }
        watched.insert(source);
    }
    let mut presence = Vec::with_capacity(markers.len() + rules.len());
    for marker in markers {
        presence.push((marker.clone(), exists(marker)));
    }
    for rule in rules {
        if exists(rule) {
            watched.insert(rule);
        } else {
            presence.push((rule.clone(), false));
        }
    }

    let mut stamped = Vec::with_capacity(watched.len());
    for path in watched {
        let meta = std::fs::metadata(path).ok()?;
        let stamp = SourceStamp::of(&meta)?;
        stamped.push((path.to_path_buf(), stamp));
    }
    // Order newest-modified/changed entries first so stale hot directories
    // fail `Proof::holds` on the very first `stat` instead of scanning cold dirs.
    stamped.sort_by(|a, b| {
        let a_ts = a.1.modified_ns.max(a.1.changed_ns);
        let b_ts = b.1.modified_ns.max(b.1.changed_ns);
        b_ts.cmp(&a_ts).then_with(|| a.0.cmp(&b.0))
    });

    Some(
        Proof::capture_with_taken(Vec::new(), stamped, Link::Follow, Some(started))?
            .with_presence(presence),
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
    // Fast-reject before statting every directory's ignore files when `root`
    // itself was modified within the settle window.
    if std::fs::metadata(root)
        .ok()
        .and_then(|meta| SourceStamp::settled(&meta, started))
        .is_none()
    {
        return;
    }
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
    let Some(proof) = capture_newest_first_proof(root, &sources, &rules, &markers, started) else {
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
