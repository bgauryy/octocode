//! Bounded per-client `ChangesetTracker` (`<= 16` clients, `<= 64` files/client) and soft
//! `60 s` advisory path leases across concurrent coding agents.

use std::collections::{HashMap, VecDeque};
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::roots::ResolvedPath;

const MAX_CHANGESETS: usize = 16;
const MAX_FILES_PER_CHANGESET: usize = 64;
const MAX_INLINE_SNAPSHOT_BYTES: usize = 256 * 1024;
const PATH_LEASE_TTL: Duration = Duration::from_mins(1);

#[derive(Debug, Clone)]
pub(crate) struct OriginalFile {
    pub root: PathBuf,
    pub root_rel: PathBuf,
    pub full: PathBuf,
    /// `Some(pre_edit_text)` when modifying an existing file `<= 256 KiB`, `None` when newly created.
    pub before: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ClientChangeset {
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
}

/// Shared tracker recording pre-edit snapshots and advisory `60 s` path leases across threads.
#[derive(Clone, Default)]
pub(crate) struct ChangesetTracker {
    inner: Arc<Mutex<State>>,
}

impl ChangesetTracker {
    /// Records the pre-edit state of `resolved` for `client` and checks active `60 s` path leases.
    /// Returns an advisory warning when another distinct `client` holds an unexpired lease and the
    /// caller omitted `expected_revision`.
    pub(crate) fn record_write(
        &self,
        client: &str,
        resolved: &ResolvedPath,
        pre_text: Option<&str>,
        had_expected_revision: bool,
    ) -> Option<String> {
        let now = Instant::now();
        let mut st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        st.leases.retain(|_, l| l.expires_at > now);

        let lease_warning = st.leases.get(&resolved.full).and_then(|existing| {
            (existing.client != client && !had_expected_revision).then(|| {
                format!(
                    "Advisory: `{}` is also being edited by `{}` (pass `expectedRevision` to coordinate).",
                    resolved.shown, existing.client
                )
            })
        });
        st.leases.insert(
            resolved.full.clone(),
            Lease {
                client: client.to_owned(),
                expires_at: now + PATH_LEASE_TTL,
            },
        );

        let can_snapshot = pre_text.is_none_or(|t| t.len() <= MAX_INLINE_SNAPSHOT_BYTES);
        if !can_snapshot {
            return lease_warning;
        }

        let pos = st.changesets.iter().position(|cs| cs.client == client);
        let idx = if let Some(i) = pos {
            i
        } else {
            if st.changesets.len() >= MAX_CHANGESETS {
                st.changesets.pop_front();
            }
            st.changesets.push_back(ClientChangeset {
                client: client.to_owned(),
                files: Vec::new(),
            });
            st.changesets.len() - 1
        };

        let cs = &mut st.changesets[idx];
        let already_recorded = cs.files.iter().any(|f| f.full == resolved.full);
        if !already_recorded && cs.files.len() < MAX_FILES_PER_CHANGESET {
            cs.files.push(OriginalFile {
                root: resolved.root.clone(),
                root_rel: resolved.root_rel.clone(),
                full: resolved.full.clone(),
                before: pre_text.map(str::to_owned),
            });
        }
        lease_warning
    }

    /// Summary rows `(client_name, touched_file_count)` for the `Activity` panel header.
    pub(crate) fn summaries(&self) -> Vec<(String, usize)> {
        let st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        st.changesets
            .iter()
            .filter(|cs| !cs.files.is_empty())
            .map(|cs| (cs.client.clone(), cs.files.len()))
            .collect()
    }

    /// Pops and returns the tracked changeset for `client` so the caller can revert its files.
    pub(crate) fn take_client(&self, client: &str) -> Option<ClientChangeset> {
        let mut st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        st.leases.retain(|_, l| l.client != client);
        let idx = st.changesets.iter().position(|cs| cs.client == client)?;
        st.changesets.remove(idx)
    }

    #[cfg(test)]
    pub(crate) fn record_for_path(
        &self,
        client: &str,
        root: &Path,
        rel: &str,
        pre_text: Option<&str>,
        had_expected_revision: bool,
    ) -> Option<String> {
        let resolved = ResolvedPath {
            root: root.to_path_buf(),
            root_rel: PathBuf::from(rel),
            full: root.join(rel),
            shown: rel.to_owned(),
        };
        self.record_write(client, &resolved, pre_text, had_expected_revision)
    }
}
