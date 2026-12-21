//! Content-verified materialization snapshots and their filesystem transaction.
use super::writer::SkippedFile;
use super::{EntryKind, MaterializeSkips, Snapshot, TreeEntry, materialize_root, write_error};
use octocode_github::{ProviderError, ProviderErrorKind, RequestContext};
use octocode_io::lock::{LockError, LockedFile, lock_within};
use octocode_runtime_base::private_file::{BeneathDir, read_limited};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsString,
    io,
    path::{Component, Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

const FORMAT: &str = "octocode-materialize";
const MANIFEST_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::gh_structure) struct FileIdentity {
    pub(super) bytes: u64,
    sha256: String,
}

impl FileIdentity {
    pub(super) fn of(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.len() as u64,
            sha256: octocode_engine::digest::sha256(bytes),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    owner: String,
    repo: String,
    commit: String,
    files: BTreeMap<String, FileIdentity>,
    skipped: BTreeMap<String, SkippedFile>,
    /// The text of each link read, by its path: a repeat reads none again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    links: BTreeMap<String, String>,
}

struct ManifestState {
    manifest: Manifest,
    dirty: bool,
    generation: u64,
    by_oid: HashMap<String, Vec<String>>,
    selected_paths: HashSet<String>,
    staged_writes: BTreeMap<String, FileIdentity>,
}

#[derive(Clone)]
pub(super) struct SnapshotCheckpoint {
    home: PathBuf,
    root: PathBuf,
    owner: String,
    repo: String,
    parent: Arc<BeneathDir>,
    manifest_name: OsString,
    state: Arc<Mutex<ManifestState>>,
}

struct ActiveCheckpoint {
    id: u64,
    source_id: Option<usize>,
    checkpoint: SnapshotCheckpoint,
}

static NEXT_CHECKPOINT_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE_CHECKPOINTS: LazyLock<Mutex<Vec<ActiveCheckpoint>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn checkpoint_for(
    source_id: Option<usize>,
    owner: &str,
    repo: &str,
) -> Option<SnapshotCheckpoint> {
    let source_id = source_id?;
    let active = lock(&ACTIVE_CHECKPOINTS);
    let mut matched: Option<&SnapshotCheckpoint> = None;
    for entry in active.iter() {
        if entry.source_id == Some(source_id)
            && entry.checkpoint.owner == owner
            && entry.checkpoint.repo == repo
        {
            if matched.is_some() {
                return None;
            }
            matched = Some(&entry.checkpoint);
        }
    }
    matched.cloned()
}

fn checkpoint_by_root(root: &Path) -> Option<SnapshotCheckpoint> {
    let active = lock(&ACTIVE_CHECKPOINTS);
    active
        .iter()
        .find(|entry| entry.checkpoint.root == root)
        .map(|entry| entry.checkpoint.clone())
}

impl SnapshotCheckpoint {
    fn index_entries(&self, entries: &[TreeEntry]) {
        let mut by_oid: HashMap<String, Vec<String>> = HashMap::new();
        let mut selected_paths: HashSet<String> = HashSet::new();
        for entry in entries {
            if entry.kind == EntryKind::File
                && crate::gh_shared::is_repo_relative(&entry.path)
                && !octocode_runtime_base::policy::discovery::is_sensitive_repository_file(
                    &entry.path,
                )
            {
                selected_paths.insert(entry.path.clone());
                if let Some(oid) = &entry.oid {
                    let paths = by_oid.entry(oid.clone()).or_default();
                    if !paths.contains(&entry.path) {
                        paths.push(entry.path.clone());
                    }
                }
            }
        }
        let mut state = lock(&self.state);
        state.by_oid = by_oid;
        state.selected_paths = selected_paths;
    }

    fn stage_written_file(&self, relative: &str, bytes: &[u8]) {
        let mut state = lock(&self.state);
        if state.selected_paths.contains(relative) {
            state
                .staged_writes
                .insert(relative.to_owned(), FileIdentity::of(bytes));
        }
    }

    /// Writes each repo-relative text file matching `oid` atomically to disk
    /// and stages its SHA-256 [`FileIdentity`] into the manifest state so an
    /// interrupted wave can checkpoint already-verified blobs without ever
    /// marking binary, unverified, or partially written blobs complete.
    pub(super) fn record_blob(&self, oid: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        let paths = {
            let state = lock(&self.state);
            state.by_oid.get(oid).cloned().unwrap_or_default()
        };
        if paths.is_empty() {
            return Ok(());
        }
        if octocode_engine::text::admit(bytes, octocode_engine::text::Decoding::Lenient).is_err() {
            return Ok(());
        }
        let identity = FileIdentity::of(bytes);
        for relative in paths {
            write_file_sync(&self.home, &self.root, Path::new(&relative), bytes)
                .map_err(|error| write_error("write materialized file", &error))?;
            let mut state = lock(&self.state);
            state.manifest.skipped.remove(&relative);
            state.manifest.files.insert(relative, identity.clone());
            state.generation = state.generation.wrapping_add(1);
            state.dirty = true;
        }
        Ok(())
    }

    pub(super) async fn flush(&self) -> Result<(), ProviderError> {
        let snapshot = {
            let state = lock(&self.state);
            if !state.dirty {
                return Ok(());
            }
            let bytes = serde_json::to_vec(&state.manifest)
                .map_err(|error| storage_error(error.to_string()))?;
            (state.generation, bytes)
        };
        let (generation, bytes) = snapshot;
        let (parent, name) = (self.parent.clone(), self.manifest_name.clone());
        blocking("write materialize manifest", move || {
            parent.write_atomic(&name, &bytes)
        })
        .await?;
        let mut state = lock(&self.state);
        if state.generation == generation {
            state.dirty = false;
        }
        Ok(())
    }
}

pub(super) struct Store {
    pub(super) root: PathBuf,
    checkpoint_id: u64,
    checkpoint: SnapshotCheckpoint,
    _lease: LockedFile,
}

impl Drop for Store {
    fn drop(&mut self) {
        {
            let mut active = lock(&ACTIVE_CHECKPOINTS);
            active.retain(|entry| entry.id != self.checkpoint_id);
        }
        let flush_bytes = {
            let mut state = lock(&self.checkpoint.state);
            if !state.staged_writes.is_empty() {
                let staged = std::mem::take(&mut state.staged_writes);
                for (path, identity) in staged {
                    state.manifest.skipped.remove(&path);
                    state.manifest.files.insert(path, identity);
                }
                state.dirty = true;
            }
            if !state.dirty {
                None
            } else {
                state.dirty = false;
                serde_json::to_vec(&state.manifest).ok()
            }
        };
        if let Some(bytes) = flush_bytes {
            drop(
                self.checkpoint
                    .parent
                    .write_atomic(&self.checkpoint.manifest_name, &bytes),
            );
        }
    }
}

impl Store {
    pub(super) async fn open(
        snapshot: &Snapshot<'_>,
        context: &RequestContext,
    ) -> Result<Self, ProviderError> {
        context.budget.check()?;
        for segment in [snapshot.owner, snapshot.repo, snapshot.commit] {
            if !matches!(Path::new(segment).components().next(), Some(Component::Normal(name)) if name == segment)
            {
                return Err(ProviderError::new(
                    ProviderErrorKind::Validation,
                    "Invalid materialize snapshot path segment",
                ));
            }
        }
        let home = snapshot.root.to_path_buf();
        let parent_path = materialize_root(&home)
            .join(snapshot.owner)
            .join(snapshot.repo);
        let parent = Arc::new(directory(&home, &parent_path).await?);
        let lock_name = OsString::from(format!("{}.lock", snapshot.commit));
        let lease = loop {
            context.budget.check()?;
            let parent = parent.clone();
            let name = lock_name.clone();
            let result = tokio::task::spawn_blocking(move || {
                let file = parent.open_lock(&name).map_err(|error| {
                    LockError::Io(io::Error::new(
                        error.kind(),
                        format!("open snapshot lock: {error}"),
                    ))
                })?;
                lock_within(file, Duration::ZERO, Duration::ZERO)
            })
            .await
            .map_err(worker_error)?;
            match result {
                Ok(lease) => break lease,
                Err(LockError::Io(error)) => {
                    return Err(write_error("lock materialize snapshot", &error));
                }
                Err(LockError::Busy) => {
                    context
                        .budget
                        .wait(tokio::time::sleep(Duration::from_millis(20)))
                        .await?;
                }
            }
        };
        let root = parent_path.join(snapshot.commit);
        let manifest_name = OsString::from(format!("{}.manifest.json", snapshot.commit));
        let reader = parent.clone();
        let name = manifest_name.clone();
        let loaded = blocking("read materialize manifest", move || {
            match reader.open_file(&name) {
                Ok(file) => read_limited(file, MANIFEST_BYTES).map(Some),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error),
            }
        })
        .await?;
        let has_manifest = loaded.is_some();
        let manifest = match loaded {
            Some(bytes) => {
                let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|error| {
                    storage_error(format!("Invalid materialize manifest: {error}"))
                })?;
                if manifest.format != FORMAT
                    || manifest.owner != snapshot.owner
                    || manifest.repo != snapshot.repo
                    || manifest.commit != snapshot.commit
                {
                    return Err(storage_error(
                        "Materialize manifest identity does not match its snapshot",
                    ));
                }
                manifest
            }
            None => Manifest {
                format: FORMAT.into(),
                owner: snapshot.owner.into(),
                repo: snapshot.repo.into(),
                commit: snapshot.commit.into(),
                files: BTreeMap::new(),
                skipped: BTreeMap::new(),
                links: BTreeMap::new(),
            },
        };
        directory(&home, &root).await?;
        if !has_manifest {
            let unchecked = root.clone();
            let nonempty = blocking("inspect unrecorded materialize directory", move || {
                Ok(std::fs::read_dir(unchecked)?.next().is_some())
            })
            .await?;
            if nonempty {
                return Err(storage_error(
                    "Materialize directory has files but no identity manifest; use a fresh output directory",
                ));
            }
        }
        let checkpoint = SnapshotCheckpoint {
            home: home.clone(),
            root: root.clone(),
            owner: snapshot.owner.into(),
            repo: snapshot.repo.into(),
            parent,
            manifest_name,
            state: Arc::new(Mutex::new(ManifestState {
                manifest,
                dirty: !has_manifest,
                generation: 0,
                by_oid: HashMap::new(),
                selected_paths: HashSet::new(),
                staged_writes: BTreeMap::new(),
            })),
        };
        let checkpoint_id = NEXT_CHECKPOINT_ID.fetch_add(1, Ordering::Relaxed);
        let source_id = snapshot
            .blobs
            .map(|source| std::ptr::from_ref(source).addr());
        lock(&ACTIVE_CHECKPOINTS).push(ActiveCheckpoint {
            id: checkpoint_id,
            source_id,
            checkpoint: checkpoint.clone(),
        });
        let store = Self {
            root,
            checkpoint_id,
            checkpoint,
            _lease: lease,
        };
        if !has_manifest {
            store.checkpoint.flush().await?;
        }
        Ok(store)
    }

    /// The identity of `relative` when this snapshot already holds it: the
    /// manifest records it and the file on disk still has exactly those
    /// bytes. A repeat materialize keeps that copy instead of reading the
    /// file again, so the snapshot, not a saved provider answer, owns each
    /// body.
    pub(super) async fn kept(&self, home: &Path, relative: &str) -> Option<FileIdentity> {
        let identity = lock(&self.checkpoint.state)
            .manifest
            .files
            .get(relative)?
            .clone();
        let (home, file) = (home.to_path_buf(), self.root.join(relative));
        tokio::task::spawn_blocking(move || {
            use std::io::Read;
            let directory = BeneathDir::open(&home, file.parent()?).ok()?;
            let file = directory.open_file(file.file_name()?).ok()?;
            let (bytes, sha256) = octocode_engine::digest::copy_hashed(
                file.take(identity.bytes.saturating_add(1)),
                io::sink(),
            )
            .ok()?;
            (bytes == identity.bytes && sha256 == identity.sha256).then_some(identity)
        })
        .await
        .ok()
        .flatten()
    }

    /// The text of the link at `path`, once a call read it.
    pub(super) fn link_text(&self, path: &str) -> Option<String> {
        lock(&self.checkpoint.state)
            .manifest
            .links
            .get(path)
            .cloned()
    }

    /// Keep the text of the link at `path` in the manifest.
    pub(super) fn note_link(&self, path: String, text: String) {
        let mut state = lock(&self.checkpoint.state);
        state.manifest.links.insert(path, text);
        state.generation = state.generation.wrapping_add(1);
        state.dirty = true;
    }

    /// Skips before a saved cursor, restricted to this selection. A snapshot
    /// may also hold outcomes from materializing another path or filter.
    pub(super) fn prior_skips(&self, entries: &[TreeEntry], read_limit: usize) -> MaterializeSkips {
        let state = lock(&self.checkpoint.state);
        let mut skips = MaterializeSkips::new(read_limit);
        for entry in entries {
            if let Some(skipped) = state.manifest.skipped.get(&entry.path) {
                skips.restore(&entry.path, skipped);
            }
        }
        skips
    }

    /// A cursor only advances past prior files that this snapshot still
    /// verifies, or an explicitly recorded skip. A new, edited or incomplete
    /// snapshot resumes from its first missing identity instead.
    pub(super) async fn resume_offset(
        &self,
        home: &Path,
        entries: &[TreeEntry],
        requested: usize,
        context: &RequestContext,
    ) -> Result<usize, ProviderError> {
        let mut resolved = requested;
        for (index, entry) in entries[..requested].iter().enumerate() {
            context.budget.check()?;
            let is_skipped = lock(&self.checkpoint.state)
                .manifest
                .skipped
                .contains_key(&entry.path);
            if entry.kind == EntryKind::File
                && !is_skipped
                && self.kept(home, &entry.path).await.is_none()
            {
                resolved = index;
                break;
            }
        }
        self.checkpoint.index_entries(&entries[resolved..]);
        Ok(resolved)
    }

    pub(super) async fn record(
        &mut self,
        files: Vec<(String, FileIdentity)>,
        skips: &MaterializeSkips,
    ) -> Result<(), ProviderError> {
        let skipped = skips.recorded();
        let should_save = {
            let mut state = lock(&self.checkpoint.state);
            state.staged_writes.clear();
            if !files.is_empty() || !skipped.is_empty() {
                for (path, _) in &files {
                    state.manifest.skipped.remove(path);
                }
                state.manifest.files.extend(files);
                state.manifest.skipped.extend(skipped);
                state.generation = state.generation.wrapping_add(1);
                state.dirty = true;
            }
            state.dirty
        };
        if should_save {
            self.checkpoint.flush().await?;
        }
        Ok(())
    }
}

pub(super) async fn write_file(
    home: &Path,
    root: &Path,
    relative: &str,
    bytes: &[u8],
) -> Result<(), ProviderError> {
    let checkpoint = checkpoint_by_root(root);
    let (home, root, relative_owned, bytes) = (
        home.to_path_buf(),
        root.to_path_buf(),
        relative.to_owned(),
        bytes.to_vec(),
    );
    blocking("write materialized file", move || {
        write_file_sync(&home, &root, Path::new(&relative_owned), &bytes)?;
        if let Some(checkpoint) = checkpoint {
            checkpoint.stage_written_file(&relative_owned, &bytes);
        }
        Ok(())
    })
    .await
}

fn write_file_sync(home: &Path, root: &Path, relative: &Path, bytes: &[u8]) -> io::Result<()> {
    let dest = root.join(relative);
    let parent = dest
        .parent()
        .ok_or_else(|| io::Error::other("File has no parent"))?;
    let directory = BeneathDir::create_all(home, parent)?;
    let name = dest
        .file_name()
        .ok_or_else(|| io::Error::other("File has no name"))?;
    // A file already on disk with exactly these bytes is not rewritten;
    // any other content (edited, truncated, replaced) is restored.
    if holds_exactly(&directory, name, bytes) {
        return Ok(());
    }
    directory.write_atomic(name, bytes)?;
    if !directory.still_at(home, parent)? {
        return Err(io::Error::other("Materialize directory moved during write"));
    }
    Ok(())
}

/// Write the link `relative` holding `text`, a path the caller proved to stay
/// in the snapshot; `false` when the platform or another entry of that name
/// keeps it out.
pub(super) async fn write_link(
    home: &Path,
    root: &Path,
    relative: &str,
    text: &str,
) -> Result<bool, ProviderError> {
    let (home, dest, text) = (home.to_path_buf(), root.join(relative), PathBuf::from(text));
    blocking("write materialized link", move || {
        write_link_sync(&home, &dest, &text)
    })
    .await
}

#[cfg(unix)]
fn write_link_sync(home: &Path, dest: &Path, text: &Path) -> io::Result<bool> {
    let parent = dest
        .parent()
        .ok_or_else(|| io::Error::other("Link has no parent"))?;
    // A folder of the link is real, never a link itself.
    let directory = match BeneathDir::create_all(home, parent) {
        Ok(directory) => directory,
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => return Ok(false),
        Err(error) => return Err(error),
    };
    match std::fs::read_link(dest) {
        Ok(found) if found == text => return Ok(true),
        Ok(_) => std::fs::remove_file(dest)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        // A file or folder of this name is there: the file system folds the
        // two names into one, and the content stays.
        Err(_) => return Ok(false),
    }
    std::os::unix::fs::symlink(text, dest)?;
    if !directory.still_at(home, parent)? {
        return Err(io::Error::other("Materialize directory moved during write"));
    }
    Ok(true)
}

/// Creating a link takes a privilege elsewhere: it is named instead.
#[cfg(not(unix))]
fn write_link_sync(_home: &Path, _dest: &Path, _text: &Path) -> io::Result<bool> {
    Ok(false)
}

/// Whether the file `name` in `directory` is there and holds exactly `bytes`.
fn holds_exactly(directory: &BeneathDir, name: &std::ffi::OsStr, bytes: &[u8]) -> bool {
    use std::io::Read;
    let Ok(mut file) = directory.open_file(name) else {
        return false;
    };
    let mut block = vec![0_u8; bytes.len().clamp(1, 64 * 1024)];
    for expected in bytes.chunks(block.len()) {
        let found = &mut block[..expected.len()];
        if file.read_exact(found).is_err() || found != expected {
            return false;
        }
    }
    // One byte past the expected length proves a longer file without
    // reading all of it. Interrupted reads do not change its identity.
    loop {
        match file.read(&mut block[..1]) {
            Ok(read) => return read == 0,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return false,
        }
    }
}

async fn directory(home: &Path, path: &Path) -> Result<BeneathDir, ProviderError> {
    let (home, path) = (home.to_path_buf(), path.to_path_buf());
    blocking("create materialize directory", move || {
        BeneathDir::create_all(&home, &path)
    })
    .await
}

async fn blocking<T: Send + 'static>(
    action: &'static str,
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, ProviderError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(worker_error)?
        .map_err(|error| write_error(action, &error))
}

fn worker_error(error: tokio::task::JoinError) -> ProviderError {
    storage_error(format!("Materialize filesystem worker failed: {error}"))
}
fn storage_error(message: impl Into<String>) -> ProviderError {
    ProviderError::new(ProviderErrorKind::Configuration, message)
}
