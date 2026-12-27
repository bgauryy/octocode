//! Whether a snapshot still matches its sources: stamps, digests, inputs and
//! the change list.
use super::*;
use crate::ast_graph::walk_scope::build_admission;
use octocode_engine::stamp::SourceStamp;

#[cfg(test)]
mod policy_tests;
mod scope_proof;
pub(super) use scope_proof::settled_scope_proof;
use scope_proof::{file_dirs, scope_proven};

/// Whether the file at `path` still holds the bytes `digest` names, `None`
/// when it cannot be read. A stamp recorded at ingest that still equals the
/// file's size and change times proves it without a read (the stamp was
/// taken only for a settled file, see [`octocode_engine::stamp::SourceStamp`]);
/// any difference, or no stamp, falls back to hashing the content.
pub(crate) fn source_matches(
    path: &Path,
    digest: &str,
    stamp: Option<&SourceStamp>,
) -> Option<bool> {
    octocode_engine::digest::source_matches_stamp_or_sha256(path, digest, stamp)
}

/// The linking configs a build of the snapshot's files read (see
/// [`super::super::freshness::config_inputs`]), recorded in its manifest.
pub(super) fn snapshot_inputs(
    paths: &PathPolicy,
    root: &Path,
    tables: &format::GraphTables,
) -> BTreeMap<String, String> {
    let files = tables
        .nodes
        .iter()
        .filter(|node| node.kind == format::NodeKind::File)
        .map(|node| tables.str(node.key));
    super::super::freshness::config_inputs(
        paths,
        root,
        &super::super::freshness::scope_dirs(root, files),
    )
}

/// A digest of the stamps behind a snapshot's config inputs: every directory
/// a build lists for configs (`scope_dirs`, keyed as it keys them) and every
/// config in `keys`. A later equal digest proves the same names and bytes
/// without listing or hashing: a listing's added or removed entry moves its
/// directory's stamp, an edit moves the config's, on the terms of
/// [`source_matches`]. `None` when a stamp is refused or the path policy
/// refuses a config.
fn input_stamps<'a>(
    paths: &PathPolicy,
    root: &Path,
    tables: &format::GraphTables,
    keys: impl Iterator<Item = &'a str>,
    stamp_of: impl Fn(&std::fs::Metadata) -> Option<SourceStamp>,
) -> Option<String> {
    let mut proof = octocode_engine::digest::HashWriter::default();
    let mut stamped = |path: &Path, name: &[u8]| {
        let stamp = stamp_of(&std::fs::metadata(path).ok()?)?;
        proof.update(name);
        proof.update([0]);
        for part in [stamp.size, stamp.modified_ns, stamp.changed_ns, stamp.inode] {
            proof.update(part.to_le_bytes());
        }
        Some(())
    };
    // `scope_dirs` of no files is the root and its ancestors inside the
    // repository; the directories of the files, as `&str`, cost far less to
    // collect than its paths, on every query.
    for dir in super::super::freshness::scope_dirs(root, []) {
        stamped(&dir, dir.as_os_str().as_encoded_bytes())?;
    }
    for dir in file_dirs(tables) {
        stamped(&root.join(dir), dir.as_bytes())?;
    }
    for key in keys {
        let (mut dir, mut name) = (root, key);
        while let Some(rest) = name.strip_prefix("../") {
            dir = dir.parent()?;
            name = rest;
        }
        let valid = paths.validate_read(dir.join(name)).ok()?;
        stamped(&valid.canonical, key.as_bytes())?;
    }
    Some(hex::encode(proof.finalize()))
}

/// Settled stamps of the inputs a build read, taken before it hashes them
/// ([`snapshot_inputs`]), so a later write moves a stamp past what was hashed.
/// Unix only: elsewhere a directory's stamp is its modification time alone,
/// which not every filesystem moves when an entry is added.
pub(super) fn settled_input_stamps(
    paths: &PathPolicy,
    root: &Path,
    tables: &format::GraphTables,
    keys: &BTreeMap<String, String>,
) -> Option<String> {
    if !cfg!(unix) {
        return None;
    }
    let now = octocode_engine::stamp::settle_clock();
    input_stamps(
        paths,
        root,
        tables,
        keys.keys().map(String::as_str),
        |meta| SourceStamp::settled(meta, now),
    )
}

/// Whether the scope's directories list configs other than `inputs`: one the
/// path policy withheld is no input now and is one once admitted, with no
/// stamp recorded to show it, so such a snapshot takes no proof.
pub(super) fn withholds_configs(
    root: &Path,
    tables: &format::GraphTables,
    inputs: &BTreeMap<String, String>,
) -> bool {
    let files = tables
        .nodes
        .iter()
        .filter(|node| node.kind == format::NodeKind::File)
        .map(|node| tables.str(node.key));
    let listed = super::super::freshness::scope_dirs(root, files)
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .filter(|entry| {
            super::super::freshness::is_global_config(&entry.file_name().to_string_lossy())
                && entry.file_type().is_ok_and(|kind| kind.is_file())
        })
        .count();
    listed != inputs.len()
}

/// Whether the snapshot's recorded input proof still holds, so its configs
/// need neither a listing nor a hash.
fn inputs_proven(
    paths: &PathPolicy,
    root: &Path,
    tables: &format::GraphTables,
    manifest: &Value,
) -> bool {
    let Some(recorded) = manifest["inputProof"].as_str() else {
        return false;
    };
    let keys = manifest["inputs"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, _)| key.as_str());
    input_stamps(paths, root, tables, keys, SourceStamp::of).as_deref() == Some(recorded)
}

/// The source files a re-ingest of `root` would scan, root-relative: the one
/// default prune, the caller's exclusions and `.gitignore`, graph-fact
/// extensions and the files its language globs name, and what the build's
/// own admission ([`build_admission`]) lets through: a source the path policy
/// withholds is no source to scan.
pub(super) fn scope_files(
    paths: &PathPolicy,
    root: &Path,
    scope: &crate::ast_graph::build_scope::BuildScope,
    selected: Option<&Path>,
    extensions: &[String],
    dir: &mut dyn FnMut(&Path),
) -> BTreeSet<String> {
    #[cfg(test)]
    SCOPE_WALKS.with(|walks| walks.set(walks.get() + 1));
    let globs = scope
        .language_globs
        .values()
        .flatten()
        .filter_map(|pattern| {
            octocode_engine::search::glob::set(
                root,
                [pattern.as_str()].into_iter(),
                "languageGlobs",
            )
            .ok()
            .flatten()
        })
        .collect::<Vec<_>>();
    // The caller's exclusions as the build's walk reads them: a matching
    // directory is never entered, and `!x` excludes like `x`. A snapshot's
    // globs already compiled at build time, so `ok()` drops none.
    let excluded = octocode_engine::search::glob::compile(root, &[], &scope.exclude).ok();
    let admission = build_admission(paths, root);
    // The walk is depth first: a withheld directory's entries follow it.
    let mut withheld: Option<PathBuf> = None;
    let mut current = BTreeSet::new();
    let selected = selected.map(Path::to_owned);
    for entry in octocode_tools_shared::pruned_walk_in(
        root,
        scope.walk.default_excludes,
        [],
        (scope.walk.ignore, paths.global_ignore()),
        move |entry| {
            if selected
                .as_deref()
                .is_some_and(|file| entry.depth() != 0 && entry.path() != file)
            {
                return false;
            }
            let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
            !excluded
                .as_ref()
                .is_some_and(|globs| globs.excludes(entry.path(), is_dir))
        },
    )
    .build()
    .flatten()
    {
        let path = entry.path();
        if withheld.as_ref().is_some_and(|held| path.starts_with(held)) {
            continue;
        }
        if path != root && !admission.admit(path, entry.file_type(), |_| false) {
            withheld = entry
                .file_type()
                .is_some_and(|kind| kind.is_dir())
                .then(|| path.to_path_buf());
            continue;
        }
        if entry.file_type().is_some_and(|kind| kind.is_dir()) {
            dir(path);
        }
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase());
        if !ext.is_some_and(|ext| extensions.contains(&ext))
            && !globs
                .iter()
                .any(|matcher| octocode_engine::search::glob::matches(matcher, path, false))
        {
            continue;
        }
        if let Ok(rel) = path.strip_prefix(root) {
            current.insert(octocode_engine::text::slash_path(rel));
        }
    }
    current
}

/// Derives [`scope_files`] from an already-collected [`octocode_engine::search::walk::WalkSnapshot`]
/// without performing any filesystem traversal.
pub(super) fn scope_files_from_snapshot(
    snapshot: &octocode_engine::search::walk::WalkSnapshot,
    paths: &PathPolicy,
    root: &Path,
    scope: &crate::ast_graph::build_scope::BuildScope,
    extensions: &[String],
    dir: &mut dyn FnMut(&Path),
) -> BTreeSet<String> {
    let globs = scope
        .language_globs
        .values()
        .flatten()
        .filter_map(|pattern| {
            octocode_engine::search::glob::set(
                root,
                [pattern.as_str()].into_iter(),
                "languageGlobs",
            )
            .ok()
            .flatten()
        })
        .collect::<Vec<_>>();
    let excluded = octocode_engine::search::glob::compile(root, &[], &scope.exclude).ok();
    let admission = build_admission(paths, root);
    let mut skip_deeper_than: Option<u32> = None;
    let mut current = BTreeSet::new();

    for step in snapshot.steps() {
        if let Some(cut) = skip_deeper_than {
            if step.depth() > cut {
                continue;
            }
            skip_deeper_than = None;
        }
        let octocode_engine::types::SnapshotStep::Entry {
            rel_path,
            depth,
            file_type,
        } = step
        else {
            continue;
        };
        let path = if *depth == 0 {
            root.to_path_buf()
        } else {
            snapshot.resolve(rel_path)
        };
        let is_dir = file_type.is_some_and(|kind| kind.is_dir());
        let is_file = file_type.is_some_and(|kind| kind.is_file());
        if excluded
            .as_ref()
            .is_some_and(|globs| globs.excludes(&path, is_dir))
        {
            if is_dir {
                skip_deeper_than = Some(*depth);
            }
            continue;
        }
        if path != root && !admission.admit(&path, *file_type, |_| false) {
            if is_dir {
                skip_deeper_than = Some(*depth);
            }
            continue;
        }
        if is_dir {
            dir(&path);
        }
        if !is_file {
            continue;
        }
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase());
        if !ext.is_some_and(|ext| extensions.contains(&ext))
            && !globs
                .iter()
                .any(|matcher| octocode_engine::search::glob::matches(matcher, &path, false))
        {
            continue;
        }
        if let Ok(rel) = path.strip_prefix(root) {
            current.insert(octocode_engine::text::slash_path(rel));
        }
    }
    current
}

#[cfg(test)]
thread_local! {
    /// Tests: the source walks this thread's freshness checks and proofs ran.
    pub(super) static SCOPE_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Tests: the freshness checks ([`snapshot_changes`]) this thread ran.
    pub(super) static FRESHNESS_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) type SnapshotHook = std::sync::Arc<dyn Fn(&str) + Send + Sync>;

/// Tests: per-snapshot observer invoked inside `snapshot_changes` with the
/// snapshot id from `manifest["id"]`, keeping concurrent tests isolated from
/// sibling tests running in the same process.
#[cfg(test)]
pub(super) static SNAPSHOT_CHANGES_HOOK: std::sync::Mutex<Option<SnapshotHook>> =
    std::sync::Mutex::new(None);

/// Tests: optional hook invoked by the leader of an in-flight freshness check
/// right after registering the flight, allowing concurrent tests to align
/// sibling threads deterministically before the leader finishes.
#[cfg(test)]
pub(super) static FRESHNESS_FLIGHT_HOOK: std::sync::Mutex<Option<SnapshotHook>> =
    std::sync::Mutex::new(None);

/// One way the tree differs from a snapshot of it.
pub(crate) struct Change {
    pub file: String,
    /// `changed`, `missing`, `added`, or `excluded` (still present, but a
    /// re-ingest would no longer scan it).
    pub status: &'static str,
    /// A linking config (manifest, tsconfig, ...), not a parsed source.
    pub config: bool,
}

/// A snapshot's files under `root`, where the path policy lets the freshness
/// check read them. Its keys are data: one that is not a plain relative path,
/// leaves the allowed roots through a symlink, or names a withheld file is
/// `missing`, whether or not something is there, so the check never tells
/// what lies outside. Each directory is resolved through the policy once,
/// each file costs one `lstat`, and only a symlinked file is resolved.
pub(super) struct Readable<'p> {
    paths: &'p PathPolicy,
    root: &'p Path,
    dirs: std::collections::HashMap<PathBuf, Option<PathBuf>>,
}

impl<'p> Readable<'p> {
    pub(super) fn new(paths: &'p PathPolicy, root: &'p Path) -> Self {
        Self {
            paths,
            root,
            dirs: std::collections::HashMap::new(),
        }
    }

    pub(super) fn path(&mut self, file: &str) -> Option<PathBuf> {
        let located = self.located(file)?;
        readable_at(self.paths, located).map(|(path, _)| path)
    }

    /// `file` in its directory as the policy resolves it, before the file
    /// itself is looked at: one resolution per directory.
    fn located(&mut self, file: &str) -> Option<PathBuf> {
        let relative = Path::new(file);
        if !relative
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
        {
            return None;
        }
        let lexical = self.root.join(relative);
        let (dir, name) = (lexical.parent()?, lexical.file_name()?);
        let paths = self.paths;
        if !self.dirs.contains_key(dir) {
            let resolved = paths.validate(dir).ok().map(|valid| valid.canonical);
            self.dirs.insert(dir.to_path_buf(), resolved);
        }
        Some(self.dirs.get(dir)?.as_ref()?.join(name))
    }
}

/// The file at `path` ([`Readable::located`]) when the policy lets it be
/// read, with its `lstat` when it is no link: one `lstat`, and only a
/// symlinked file is resolved.
fn readable_at(paths: &PathPolicy, path: PathBuf) -> Option<(PathBuf, Option<std::fs::Metadata>)> {
    let entry = std::fs::symlink_metadata(&path).ok()?;
    if entry.file_type().is_symlink() {
        return paths
            .validate_read(&path)
            .ok()
            .map(|valid| (valid.canonical, None));
    }
    let withheld = paths.withholds(
        &path,
        octocode_runtime_base::policy::discovery::EntryKind::File,
    );
    (entry.is_file() && !withheld).then_some((path, Some(entry)))
}

/// One source a freshness pass checks against what a build read.
pub(super) struct Source<'a> {
    /// Relative to the pass's root.
    pub file: &'a str,
    pub digest: &'a str,
    pub stamp: Option<&'a SourceStamp>,
}

/// Sources one worker claims at a time: a check is a stat or two (a hash
/// only when its stamp no longer proves it), a claim one atomic add, and a
/// snapshot of fewer sources stays on the calling thread.
const SOURCES_PER_CLAIM: usize = 256;

/// The sources that no longer hold what the build read, by index into
/// `sources`, in order: `"changed"`, or `"missing"` when unreadable.
/// Directories resolve once through `readable` on the calling thread; files
/// are checked on the engine CPU pool, in claims taken in index order. With
/// `first_only`, claims after the first difference found are skipped, while
/// every source before it is still checked: the first difference is the
/// one a sequential pass finds. A stop (`stopped`) leaves sources unchecked:
/// its caller discards the answer.
pub(super) fn source_differences(
    readable: &mut Readable<'_>,
    sources: &[Source<'_>],
    first_only: bool,
    stopped: &(dyn Fn() -> bool + Sync),
) -> Vec<(usize, &'static str)> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let located = sources
        .iter()
        .map(|source| readable.located(source.file))
        .collect::<Vec<_>>();
    let paths = readable.paths;
    let claims = sources.len().div_ceil(SOURCES_PER_CLAIM);
    let (next, first) = (AtomicUsize::new(0), AtomicUsize::new(usize::MAX));
    let check = |_| {
        let mut found = Vec::new();
        loop {
            let claim = next.fetch_add(1, Ordering::Relaxed);
            if claim >= claims || (first_only && claim > first.load(Ordering::Relaxed)) || stopped()
            {
                return found;
            }
            let end = ((claim + 1) * SOURCES_PER_CLAIM).min(sources.len());
            for at in claim * SOURCES_PER_CLAIM..end {
                let source = &sources[at];
                let matches = located[at]
                    .clone()
                    .and_then(|path| readable_at(paths, path))
                    .and_then(|(path, entry)| match entry {
                        Some(entry) => octocode_engine::digest::source_matches_metadata(
                            &path,
                            &entry,
                            source.digest,
                            source.stamp,
                        ),
                        None => source_matches(&path, source.digest, source.stamp),
                    });
                let status = match matches {
                    Some(true) => continue,
                    Some(false) => "changed",
                    None => "missing",
                };
                found.push((at, status));
                if first_only {
                    first.fetch_min(claim, Ordering::Relaxed);
                    break;
                }
            }
        }
    };
    let mut found = match octocode_engine::cpu::run_parallel(claims, check) {
        Ok(batches) => batches.into_iter().flatten().collect::<Vec<_>>(),
        Err(panic) => panic.resume_unwind(),
    };
    found.sort_unstable_by_key(|(at, _)| *at);
    if first_only {
        #[cfg_attr(
            octocode_clippy_ratchet,
            expect(
                clippy::disallowed_methods,
                reason = "the caller asked only whether anything changed: the earliest difference answers it"
            )
        )]
        found.truncate(1);
    }
    found
}

pub(crate) struct Freshness {
    pub changes: Vec<Change>,
}

/// Every way the tree under `root` differs from the snapshot `tables`
/// (`manifest` its manifest): a source edited or removed (digests, a settled
/// stamp skipping the hash), a source added (a rescan with the ingest's
/// walk), and a linking config edited, removed or added. The one
/// freshness check behind query freshness and `query stale`; `first_only`
/// stops at the first difference.
pub(crate) fn snapshot_changes(
    paths: &PathPolicy,
    root: &Path,
    tables: &format::GraphTables,
    manifest: &Value,
    first_only: bool,
) -> Freshness {
    #[cfg(test)]
    {
        FRESHNESS_CHECKS.with(|checks| checks.set(checks.get() + 1));
        let hook = SNAPSHOT_CHANGES_HOOK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(hook) = hook {
            hook(manifest["id"].as_str().unwrap_or_default());
        }
    }
    let mut changes = Vec::new();
    let done = |changes: &Vec<Change>| first_only && !changes.is_empty();
    let stamps = tables.stamps_by_node();
    let mut readable = Readable::new(paths, root);
    let sources = tables
        .digests
        .iter()
        .map(|(node, digest)| Source {
            file: tables.str(tables.nodes[*node as usize].key),
            digest: tables.str(*digest),
            stamp: stamps.get(node),
        })
        .collect::<Vec<_>>();
    for (at, status) in source_differences(&mut readable, &sources, first_only, &|| false) {
        changes.push(Change {
            file: sources[at].file.to_owned(),
            status,
            config: false,
        });
        if done(&changes) {
            return Freshness { changes };
        }
    }
    for (file, status) in scope_changes(paths, root, tables, manifest, &changes, &mut readable) {
        changes.push(Change {
            file,
            status,
            config: false,
        });
        if done(&changes) {
            return Freshness { changes };
        }
    }
    if inputs_proven(paths, root, tables, manifest) {
        return Freshness { changes };
    }
    let recorded = manifest["inputs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, digest)| Some((key.clone(), digest.as_str()?.to_owned())))
        .collect::<BTreeMap<_, _>>();
    let current = snapshot_inputs(paths, root, tables);
    for (file, status) in super::super::freshness::config_changes(&recorded, &current) {
        changes.push(Change {
            file,
            status,
            config: true,
        });
        if done(&changes) {
            break;
        }
    }
    Freshness { changes }
}

/// Sources a re-ingest would scan differently: files added under the
/// snapshot's scope (a rescan with the ingest's exclusions), and recorded
/// files it would no longer scan (gone, or now ignored or excluded) that
/// `changes` does not already report.
fn scope_changes(
    paths: &PathPolicy,
    root: &Path,
    tables: &format::GraphTables,
    manifest: &Value,
    changes: &[Change],
    readable: &mut Readable<'_>,
) -> Vec<(String, &'static str)> {
    if scope_proven(root, paths.global_ignore(), tables, manifest) {
        return Vec::new();
    }
    let recorded = tables
        .nodes
        .iter()
        .filter(|node| node.kind == format::NodeKind::File)
        .map(|node| tables.str(node.key))
        .collect::<BTreeSet<_>>();
    let extensions = manifest["registryExtensions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let current = scope_files(
        paths,
        root,
        &crate::ast_graph::build_scope::BuildScope::of_manifest(&manifest["scan"]),
        manifest["fileScope"].as_str().map(Path::new),
        &extensions,
        &mut |_| {},
    );
    let reported = changes
        .iter()
        .map(|change| change.file.as_str())
        .collect::<BTreeSet<_>>();
    let excluded = recorded
        .iter()
        .filter(|file| !current.contains(**file) && !reported.contains(**file))
        .map(|file| {
            let status = if readable.path(file).is_some() {
                "excluded"
            } else {
                "missing"
            };
            ((*file).to_owned(), status)
        });
    let added = current
        .iter()
        .filter(|file| !recorded.contains(file.as_str()))
        .map(|file| (file.clone(), "added"));
    added.chain(excluded).collect()
}

/// Polling granularity while awaiting an in-flight freshness check so
/// cancellation ends the wait promptly.
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "polling granularity for noticing a cancel while awaiting an in-flight freshness check, not a work budget"
    )
)]
const FRESHNESS_WAIT_SLICE: std::time::Duration = std::time::Duration::from_millis(25);

type FreshnessKey = (String, PathBuf, String);

#[derive(Clone, Copy)]
enum FlightState {
    Running,
    Done(bool),
    Aborted,
}

struct FreshnessFlight {
    state: std::sync::Mutex<FlightState>,
    ready: std::sync::Condvar,
}

static IN_FLIGHT_FRESHNESS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<FreshnessKey, std::sync::Arc<FreshnessFlight>>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

/// Coalesces concurrent `snapshot_changes(..., first_only: true)` checks for
/// the same `(snapshot_id, root, policy)`: while one thread checks freshness,
/// concurrent `graphQuery` callers share its in-flight result instead of
/// launching N parallel full-repo walks. Sequential callers after completion
/// run a fresh check so edits made between calls are observed immediately.
pub(crate) fn snapshot_is_fresh_coalesced(
    snapshot_id: &str,
    paths: &PathPolicy,
    root: &Path,
    tables: &format::GraphTables,
    manifest: &Value,
    cancel: &dyn CancellationCheck,
) -> Result<bool, String> {
    let key: FreshnessKey = (snapshot_id.to_owned(), root.to_path_buf(), paths.identity());
    loop {
        cancel.check()?;
        let (flight, leader) = {
            let mut map = IN_FLIGHT_FRESHNESS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(existing) = map.get(&key) {
                (std::sync::Arc::clone(existing), false)
            } else {
                let created = std::sync::Arc::new(FreshnessFlight {
                    state: std::sync::Mutex::new(FlightState::Running),
                    ready: std::sync::Condvar::new(),
                });
                map.insert(key.clone(), std::sync::Arc::clone(&created));
                (created, true)
            }
        };
        if leader {
            struct FlightGuard {
                key: FreshnessKey,
                flight: std::sync::Arc<FreshnessFlight>,
                outcome: FlightState,
            }
            impl Drop for FlightGuard {
                fn drop(&mut self) {
                    let mut map = IN_FLIGHT_FRESHNESS
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if map
                        .get(&self.key)
                        .is_some_and(|cur| std::sync::Arc::ptr_eq(cur, &self.flight))
                    {
                        map.remove(&self.key);
                    }
                    drop(map);
                    let mut state = self
                        .flight
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    *state = self.outcome;
                    self.flight.ready.notify_all();
                }
            }
            let mut guard = FlightGuard {
                key,
                flight,
                outcome: FlightState::Aborted,
            };
            #[cfg(test)]
            {
                let hook = FRESHNESS_FLIGHT_HOOK
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                if let Some(hook) = hook {
                    hook(snapshot_id);
                }
            }
            let fresh = snapshot_changes(paths, root, tables, manifest, true)
                .changes
                .is_empty();
            guard.outcome = FlightState::Done(fresh);
            return Ok(fresh);
        }
        let mut state = flight
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            match *state {
                FlightState::Done(fresh) => return Ok(fresh),
                FlightState::Aborted => break,
                FlightState::Running => {}
            }
            cancel.check()?;
            state = flight
                .ready
                .wait_timeout(state, FRESHNESS_WAIT_SLICE)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }
}
