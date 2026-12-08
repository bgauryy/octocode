//! Bounded per-client `ChangesetTracker` (`<= 16` clients, `<= 64` files/client) and soft
//! `60 s` advisory path leases across concurrent coding agents.
//!
//! Pre-edit snapshots `<= 256 KiB` stay inline in memory; larger files inside a Git repository
//! spill into `.git/objects` via `git hash-object -w --stdin` so resident heap stays bounded.

use std::collections::{HashMap, VecDeque};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::roots::ResolvedPath;

const MAX_CHANGESETS: usize = 16;
const MAX_FILES_PER_CHANGESET: usize = 64;
const MAX_INLINE_SNAPSHOT_BYTES: usize = 256 * 1024;
const PATH_LEASE_TTL: Duration = Duration::from_mins(1);

/// Pre-edit snapshot storage for one tracked file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SnapshotRef {
    Inline(String),
    GitBlob { repo_root: PathBuf, oid: String },
}

#[derive(Debug, Clone)]
pub(crate) struct OriginalFile {
    pub root: PathBuf,
    pub root_rel: PathBuf,
    pub full: PathBuf,
    /// `Some(SnapshotRef)` when modifying an existing file, `None` when newly created.
    pub before: Option<SnapshotRef>,
}

impl OriginalFile {
    /// Materializes the pre-edit UTF-8 text from inline memory or `git cat-file blob`.
    pub(crate) fn read_before_text(&self) -> Option<String> {
        match self.before.as_ref()? {
            SnapshotRef::Inline(text) => Some(text.clone()),
            SnapshotRef::GitBlob { repo_root, oid } => read_git_blob(repo_root, oid),
        }
    }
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

impl State {
    fn needs_snapshot(&self, client: &str, full: &Path) -> bool {
        let Some(cs) = self.changesets.iter().find(|cs| cs.client == client) else {
            return true;
        };
        cs.files.len() < MAX_FILES_PER_CHANGESET && !cs.files.iter().any(|f| f.full == full)
    }

    fn push_original(
        &mut self,
        client: &str,
        resolved: &ResolvedPath,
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
                root: resolved.root.clone(),
                root_rel: resolved.root_rel.clone(),
                full: resolved.full.clone(),
                before,
            });
        }
    }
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
        let (lease_warning, spill_text) = {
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

            if !st.needs_snapshot(client, &resolved.full) {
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
                Some(text) => (lease_warning, text),
            }
        };

        if let Some(blob_ref) = store_git_blob(&resolved.root, spill_text.as_bytes()) {
            let mut st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            st.push_original(client, resolved, Some(blob_ref));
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

    /// Returns a cloned view of `client`'s tracked changeset without popping it.
    pub(crate) fn peek_client(&self, client: &str) -> Option<ClientChangeset> {
        let st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        st.changesets.iter().find(|cs| cs.client == client).cloned()
    }

    /// Total heap bytes held by `SnapshotRef::Inline` snapshots across all tracked clients.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "queried by V6 heap-bound tests and memory diagnostics"
        )
    )]
    pub(crate) fn inline_heap_bytes(&self) -> usize {
        let st = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        st.changesets
            .iter()
            .flat_map(|cs| &cs.files)
            .map(|file| match &file.before {
                Some(SnapshotRef::Inline(text)) => text.len(),
                Some(SnapshotRef::GitBlob { .. }) | None => 0,
            })
            .sum()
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

fn is_valid_oid(oid: &str) -> bool {
    (40..=64).contains(&oid.len()) && oid.bytes().all(|b| b.is_ascii_hexdigit())
}

fn store_git_blob(repo_root: &Path, bytes: &[u8]) -> Option<SnapshotRef> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["hash-object", "-w", "--stdin"])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let mut stdout = child.stdout.take()?;
    let mut stderr = child.stderr.take()?;

    let (write_ok, out_buf) = std::thread::scope(|s| {
        let writer = s.spawn(move || {
            let res = stdin.write_all(bytes);
            drop(stdin);
            res.is_ok()
        });
        let err_drain = s.spawn(move || {
            let mut err = Vec::new();
            let _ = stderr.read_to_end(&mut err);
        });
        let mut out = Vec::new();
        let _ = stdout.read_to_end(&mut out);
        let _ = err_drain.join();
        (writer.join().unwrap_or(false), out)
    });

    let status = child.wait().ok()?;
    if !status.success() || !write_ok {
        return None;
    }
    let oid = String::from_utf8(out_buf).ok()?.trim().to_owned();
    if !is_valid_oid(&oid) {
        return None;
    }
    Some(SnapshotRef::GitBlob {
        repo_root: repo_root.to_path_buf(),
        oid,
    })
}

fn read_git_blob(repo_root: &Path, oid: &str) -> Option<String> {
    if !is_valid_oid(oid) {
        return None;
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["cat-file", "blob", oid])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8(out.stdout)
            .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v6_large_snapshots_spill_to_git_blobs_with_zero_inline_heap() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let init = Command::new("git")
            .arg("-C")
            .arg(root)
            .arg("init")
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .unwrap();
        assert!(init.status.success(), "git init failed");

        let tracker = ChangesetTracker::default();
        let payload_len = 512 * 1024;
        let mut expected_first = String::new();
        let mut expected_last = String::new();

        for i in 0..20usize {
            let header = format!("// file {i:02}\n");
            let mut body = String::with_capacity(payload_len);
            body.push_str(&header);
            body.extend(std::iter::repeat_n('x', payload_len - header.len()));
            if i == 0 {
                expected_first.clone_from(&body);
            }
            if i == 19 {
                expected_last.clone_from(&body);
            }
            tracker.record_for_path(
                "claude-code",
                root,
                &format!("src/big_{i:02}.rs"),
                Some(&body),
                true,
            );
        }

        assert_eq!(tracker.inline_heap_bytes(), 0);
        let cs = tracker.peek_client("claude-code").expect("tracked client");
        assert_eq!(cs.files.len(), 20);
        assert!(matches!(
            cs.files[0].before,
            Some(SnapshotRef::GitBlob { .. })
        ));
        assert_eq!(
            cs.files[0].read_before_text().as_deref(),
            Some(expected_first.as_str())
        );
        assert_eq!(
            cs.files[19].read_before_text().as_deref(),
            Some(expected_last.as_str())
        );

        // Small files stay inline and report exact heap bytes until taken.
        let small = "fn inline_ok() {}\n";
        tracker.record_for_path("codex", root, "src/small.rs", Some(small), true);
        assert_eq!(tracker.inline_heap_bytes(), small.len());
        let small_cs = tracker.take_client("codex").expect("small client");
        assert_eq!(small_cs.files[0].read_before_text().as_deref(), Some(small));
        assert_eq!(tracker.inline_heap_bytes(), 0);
    }
}
