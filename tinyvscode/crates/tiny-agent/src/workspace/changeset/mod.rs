//! Bounded per-client `ChangesetTracker` (`<= 16` clients, `<= 64` files/client) and soft
//! `60 s` advisory path leases across concurrent coding agents.
//!
//! Pre-edit snapshots `<= 256 KiB` stay inline in memory; larger files spill into a private
//! `0700`/`0600` content-addressed snapshot directory outside `.git/objects` (immune to
//! `git gc --prune=now`, works in non-Git folders, and cleans up through RAII `Drop`) so resident
//! heap stays `O(1)` per spilled file.

mod spill;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use spill::SpillDir;
pub use spill::SpillHandle;

const MAX_CHANGESETS: usize = 16;
const MAX_FILES_PER_CHANGESET: usize = 64;
const MAX_INLINE_SNAPSHOT_BYTES: usize = 256 * 1024;
const PATH_LEASE_TTL: Duration = Duration::from_mins(1);

/// Borrowed workspace-resolved path coordinates recorded for a tracked file mutation.
#[derive(Clone, Copy, Debug)]
pub struct TrackedPath<'a> {
    pub root: &'a Path,
    pub root_rel: &'a Path,
    pub full: &'a Path,
    pub shown: &'a str,
}

/// Pre-edit snapshot storage for one tracked file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotRef {
    Inline(String),
    Spill(SpillHandle),
}

#[derive(Debug, Clone)]
pub struct OriginalFile {
    pub root: PathBuf,
    pub root_rel: PathBuf,
    pub full: PathBuf,
    /// `Some(SnapshotRef)` when modifying an existing file, `None` when newly created.
    pub before: Option<SnapshotRef>,
    /// The `FileRevision` the agent last wrote, once its write has landed: Revert keeps a file
    /// whose content no longer matches it.
    pub after: Option<String>,
}

impl OriginalFile {
    /// Materializes the pre-edit UTF-8 text from inline memory or the private disk spill file.
    pub fn read_before_text(&self) -> Option<String> {
        match self.before.as_ref()? {
            SnapshotRef::Inline(text) => Some(text.clone()),
            SnapshotRef::Spill(handle) => handle.read_text(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ClientChangeset {
    pub client: String,
    pub files: Vec<OriginalFile>,
}

struct Lease {
    client: String,
    expires_at: Instant,
}

#[derive(Default)]
struct State {
    changesets: VecDeque<ClientChangeset>,
    leases: HashMap<PathBuf, Lease>,
    spill_dir: Option<Arc<SpillDir>>,
}

impl State {
    fn ensure_spill_dir(&mut self) -> Option<Arc<SpillDir>> {
        if let Some(dir) = &self.spill_dir {
            return Some(Arc::clone(dir));
        }
        let created = SpillDir::create()?;
        self.spill_dir = Some(Arc::clone(&created));
        Some(created)
    }

    fn needs_snapshot(&self, client: &str, full: &Path) -> bool {
        let Some(cs) = self.changesets.iter().find(|cs| cs.client == client) else {
            return true;
        };
        cs.files.len() < MAX_FILES_PER_CHANGESET && !cs.files.iter().any(|f| f.full == full)
    }

    fn push_original(
        &mut self,
        client: &str,
        resolved: TrackedPath<'_>,
        before: Option<SnapshotRef>,
    ) {
        let pos = self.changesets.iter().position(|cs| cs.client == client);
        let idx = if let Some(i) = pos {
            i
        } else {
            if self.changesets.len() >= MAX_CHANGESETS {
                self.changesets.pop_front();
            }
            self.changesets.push_back(ClientChangeset {
                client: client.to_owned(),
                files: Vec::new(),
            });
            self.changesets.len() - 1
        };
        let cs = &mut self.changesets[idx];
        let already_recorded = cs.files.iter().any(|f| f.full == resolved.full);
        if !already_recorded && cs.files.len() < MAX_FILES_PER_CHANGESET {
            cs.files.push(OriginalFile {
                root: resolved.root.to_path_buf(),
                root_rel: resolved.root_rel.to_path_buf(),
                full: resolved.full.to_path_buf(),
                before,
                after: None,
            });
        }
    }
}

/// Shared tracker recording pre-edit snapshots and advisory `60 s` path leases across threads.
#[derive(Clone, Default)]
pub struct ChangesetTracker {
    inner: Arc<Mutex<State>>,
}

impl ChangesetTracker {
    /// Records the pre-edit state of `resolved` for `client` and checks active `60 s` path leases.
    /// Returns an advisory warning when another distinct `client` holds an unexpired lease and the
    /// caller omitted `expected_revision`.
    pub fn record_write(
        &self,
        client: &str,
        resolved: TrackedPath<'_>,
        pre_text: Option<&str>,
        had_expected_revision: bool,
    ) -> Option<String> {
        let now = Instant::now();
        let (lease_warning, spill_text, spill_dir) = {
            let mut st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            st.leases.retain(|_, l| l.expires_at > now);

            let lease_warning = st.leases.get(resolved.full).and_then(|existing| {
                (existing.client != client && !had_expected_revision).then(|| {
                    format!(
                        "Advisory: `{}` is also being edited by `{}` (pass `expectedRevision` to coordinate).",
                        resolved.shown, existing.client
                    )
                })
            });
            st.leases.insert(
                resolved.full.to_path_buf(),
                Lease {
                    client: client.to_owned(),
                    expires_at: now + PATH_LEASE_TTL,
                },
            );

            if !st.needs_snapshot(client, resolved.full) {
                return lease_warning;
            }
            match pre_text {
                None => {
                    st.push_original(client, resolved, None);
                    return lease_warning;
                }
                Some(text) if text.len() <= MAX_INLINE_SNAPSHOT_BYTES => {
                    st.push_original(client, resolved, Some(SnapshotRef::Inline(text.to_owned())));
                    return lease_warning;
                }
                Some(text) => (lease_warning, text, st.ensure_spill_dir()),
            }
        };

        if let Some(dir) = spill_dir
            && let Some(handle) = SpillHandle::write(&dir, spill_text.as_bytes())
        {
            let mut st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            st.push_original(client, resolved, Some(SnapshotRef::Spill(handle)));
        }
        lease_warning
    }

    /// Notes that `client`'s write to `full` landed as `revision`.
    pub fn record_after(&self, client: &str, full: &Path, revision: &str) {
        let mut st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(file) = st
            .changesets
            .iter_mut()
            .find(|cs| cs.client == client)
            .and_then(|cs| cs.files.iter_mut().find(|f| f.full == full))
        {
            file.after = Some(revision.to_owned());
        }
    }

    /// Returns files a Revert kept to `client`'s changeset; a file the agent has touched again
    /// since keeps its newer record.
    pub fn put_back(&self, client: &str, files: Vec<OriginalFile>) {
        if files.is_empty() {
            return;
        }
        let mut st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if !st.changesets.iter().any(|cs| cs.client == client) {
            if st.changesets.len() >= MAX_CHANGESETS {
                st.changesets.pop_front();
            }
            st.changesets.push_back(ClientChangeset {
                client: client.to_owned(),
                files: Vec::new(),
            });
        }
        let Some(cs) = st.changesets.iter_mut().find(|cs| cs.client == client) else {
            return;
        };
        for file in files {
            if cs.files.len() < MAX_FILES_PER_CHANGESET
                && !cs.files.iter().any(|f| f.full == file.full)
            {
                cs.files.push(file);
            }
        }
    }

    /// Summary rows `(client_name, touched_file_count)` for the `Activity` panel header.
    pub fn summaries(&self) -> Vec<(String, usize)> {
        let st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        st.changesets
            .iter()
            .filter(|cs| !cs.files.is_empty())
            .map(|cs| (cs.client.clone(), cs.files.len()))
            .collect()
    }

    /// Returns a cloned view of `client`'s tracked changeset without popping it.
    pub fn peek_client(&self, client: &str) -> Option<ClientChangeset> {
        let st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        st.changesets.iter().find(|cs| cs.client == client).cloned()
    }

    /// Total heap bytes held by `SnapshotRef::Inline` snapshots across all tracked clients.
    pub fn inline_heap_bytes(&self) -> usize {
        let st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        st.changesets
            .iter()
            .flat_map(|cs| &cs.files)
            .map(|file| match &file.before {
                Some(SnapshotRef::Inline(text)) => text.len(),
                Some(SnapshotRef::Spill(_)) | None => 0,
            })
            .sum()
    }

    /// Pops and returns the tracked changeset for `client` so the caller can revert its files.
    pub fn take_client(&self, client: &str) -> Option<ClientChangeset> {
        let mut st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        st.leases.retain(|_, l| l.client != client);
        let idx = st.changesets.iter().position(|cs| cs.client == client)?;
        st.changesets.remove(idx)
    }

    pub fn record_for_path(
        &self,
        client: &str,
        root: &Path,
        rel: &str,
        pre_text: Option<&str>,
        had_expected_revision: bool,
    ) -> Option<String> {
        let root_rel = Path::new(rel);
        let full = root.join(root_rel);
        let resolved = TrackedPath {
            root,
            root_rel,
            full: &full,
            shown: rel,
        };
        self.record_write(client, resolved, pre_text, had_expected_revision)
    }

    /// Atomically reserves advisory leases on `paths` for `client`, failing without partial writes
    /// if any path is currently leased by another active agent.
    pub fn acquire_leases(
        &self,
        client: &str,
        paths: &[PathBuf],
        ttl: Duration,
    ) -> Result<(), String> {
        let now = Instant::now();
        let mut st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        st.leases.retain(|_, l| l.expires_at > now);
        for path in paths {
            if let Some(existing) = st.leases.get(path)
                && existing.client != client
            {
                return Err(format!(
                    "`{}` is leased by `{}` ({}s remaining)",
                    path.display(),
                    existing.client,
                    existing.expires_at.saturating_duration_since(now).as_secs()
                ));
            }
        }
        let expires_at = now + ttl.clamp(Duration::from_secs(5), Duration::from_mins(30));
        for path in paths {
            st.leases.insert(
                path.clone(),
                Lease {
                    client: client.to_owned(),
                    expires_at,
                },
            );
        }
        Ok(())
    }

    /// Releases leases held by `client` on `paths` (or all of `client`'s leases when `paths` is empty).
    pub fn release_leases(&self, client: &str, paths: &[PathBuf]) -> usize {
        let mut st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let before = st.leases.len();
        st.leases.retain(|p, l| {
            l.client != client || (!paths.is_empty() && !paths.iter().any(|target| target == p))
        });
        before - st.leases.len()
    }

    /// Active unexpired leases `(full_path, owner_client, remaining_secs)` sorted deterministically.
    pub fn active_leases(&self) -> Vec<(PathBuf, String, u64)> {
        let now = Instant::now();
        let mut st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        st.leases.retain(|_, l| l.expires_at > now);
        let mut out: Vec<_> = st
            .leases
            .iter()
            .map(|(p, l)| {
                (
                    p.clone(),
                    l.client.clone(),
                    l.expires_at.saturating_duration_since(now).as_secs(),
                )
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }
}

#[cfg(test)]
mod tests;
