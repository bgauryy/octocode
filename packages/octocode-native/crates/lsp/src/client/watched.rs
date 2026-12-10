//! File events for a server that registered for
//! `workspace/didChangeWatchedFiles`. The client runs no watcher: each
//! request hands it the scope's files with their stamps, and the server is
//! told what changed since the last request, so a file no request opened
//! (a new importer, a deleted module, regenerated output) still reaches
//! the server's index. A fresh process indexes the disk itself and starts
//! with no snapshot.

use super::NativeLspClient;
use octocode_engine::error::Result;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// LSP `FileChangeType`.
const CREATED: u8 = 1;
const CHANGED: u8 = 2;
const DELETED: u8 = 3;

/// The files a server was last told of (absolute path → stamp), and the
/// capture they came from: a later capture with the same key is the same
/// files and owes no comparison. Shared, never copied, between requests.
#[derive(Debug, PartialEq, Eq)]
pub struct WatchedSnapshot {
    files: BTreeMap<String, String>,
    /// [`capture_key`] of the capture whose comparison stored `files`;
    /// `None` for a snapshot built without one.
    capture: Option<String>,
}

impl std::ops::Deref for WatchedSnapshot {
    type Target = BTreeMap<String, String>;

    fn deref(&self) -> &Self::Target {
        &self.files
    }
}

impl From<BTreeMap<String, String>> for WatchedSnapshot {
    fn from(files: BTreeMap<String, String>) -> Self {
        Self {
            files,
            capture: None,
        }
    }
}

/// A source snapshot and the events that bring the server to that snapshot.
/// Build this from freshly captured files inside `sync_watched_files`' callback;
/// callers may perform capture and content comparison on their blocking worker.
/// The snapshot is keyed by absolute path, so requests rooted elsewhere in the
/// same server compare the same files. `current` is `None` when the capture
/// is the one the previous snapshot came from: the snapshot stands.
pub struct WatchedFileUpdate {
    current: Option<WatchedSnapshot>,
    changes: Vec<Value>,
}

/// What names one capture: its root, the directories it walked whole and
/// the digest of every file and stamp it found. Two captures with one key
/// found the same files at the same stamps.
fn capture_key(root: &Path, covered: &[std::path::PathBuf], digest: &str) -> String {
    let covered = covered
        .iter()
        .map(|dir| dir.to_string_lossy())
        .collect::<Vec<_>>();
    json!([root.to_string_lossy(), covered, digest]).to_string()
}

impl WatchedFileUpdate {
    /// [`Self::new`] of a capture whose files and stamps have `digest`
    /// (one digest names one set of entries): when the previous snapshot
    /// came from a capture of the same root, walked directories and digest,
    /// nothing changed and nothing is compared or rebuilt. `current` is
    /// borrowed: only a capture that differs copies its entries.
    pub fn of_capture(
        root: &Path,
        covered: &[std::path::PathBuf],
        previous: Option<&WatchedSnapshot>,
        current: &BTreeMap<String, String>,
        digest: &str,
        unchanged: impl Fn(&str, &str, &str) -> bool,
    ) -> Result<Self> {
        let capture = capture_key(root, covered, digest);
        if previous.is_some_and(|previous| previous.capture.as_deref() == Some(capture.as_str())) {
            return Ok(Self {
                current: None,
                changes: Vec::new(),
            });
        }
        Self::compared(
            root,
            covered,
            previous,
            current
                .iter()
                .map(|(path, stamp)| (path.as_str(), stamp.as_str())),
            Some(capture),
            unchanged,
        )
    }

    /// The update from `previous` to `current`, whose keys are relative to
    /// `root` (or absolute): `covered` are the directories the capture walked
    /// whole, so only a previous file under one of them that `current` lacks
    /// was deleted. A previous file outside them stays in the snapshot,
    /// unjudged. `unchanged` is called with absolute paths.
    pub fn new(
        root: &Path,
        covered: &[std::path::PathBuf],
        previous: Option<&WatchedSnapshot>,
        current: BTreeMap<String, String>,
        unchanged: impl Fn(&str, &str, &str) -> bool,
    ) -> Result<Self> {
        Self::compared(
            root,
            covered,
            previous,
            current
                .iter()
                .map(|(path, stamp)| (path.as_str(), stamp.as_str())),
            None,
            unchanged,
        )
    }

    fn compared<'a>(
        root: &Path,
        covered: &[std::path::PathBuf],
        previous: Option<&WatchedSnapshot>,
        current: impl Iterator<Item = (&'a str, &'a str)>,
        capture: Option<String>,
        unchanged: impl Fn(&str, &str, &str) -> bool,
    ) -> Result<Self> {
        let previous = previous.map(|previous| &previous.files);
        let mut current = current
            .map(|(path, stamp)| {
                (
                    root.join(path).to_string_lossy().into_owned(),
                    stamp.to_owned(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let walked = |path: &str| covered.iter().any(|dir| Path::new(path).starts_with(dir));
        let changes = previous
            .map(|previous| changed_files(previous, &current, &walked, unchanged))
            .unwrap_or_default()
            .into_iter()
            .map(|(path, kind)| {
                crate::uri::path_to_uri(&path).map(|uri| json!({ "uri": uri, "type": kind }))
            })
            .collect::<Result<Vec<Value>>>()?;
        if let Some(previous) = previous {
            for (path, stamp) in previous {
                if !walked(path) {
                    current.entry(path.clone()).or_insert_with(|| stamp.clone());
                }
            }
        }
        Ok(Self {
            current: Some(WatchedSnapshot {
                files: current,
                capture,
            }),
            changes,
        })
    }
}

impl NativeLspClient {
    /// Whether the server registered for `workspace/didChangeWatchedFiles`.
    pub async fn watches_files(&self) -> bool {
        match self.inner.connection.lock().await.as_ref() {
            Some(connection) => connection.watches_files(),
            None => false,
        }
    }

    /// Whether a scope snapshot is remembered for this server process.
    #[must_use]
    pub fn has_watched_snapshot(&self) -> bool {
        self.inner
            .watched_files
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }

    /// Capture current files, compare, notify and commit under one lock. The
    /// callback must capture its snapshot after being called, rather than pass
    /// a snapshot prepared while another request could still advance the server.
    /// Failed capture or notification leaves the previous proof intact. The
    /// first snapshot records the disk the fresh server indexed and owes no events.
    /// Failure or cancellation before that baseline retires the unproved session.
    pub async fn sync_watched_files<E, F, Fut>(&self, prepare: F) -> std::result::Result<(), E>
    where
        E: From<octocode_engine::error::Error>,
        F: FnOnce(Option<std::sync::Arc<WatchedSnapshot>>) -> Fut,
        Fut: std::future::Future<Output = std::result::Result<WatchedFileUpdate, E>>,
    {
        let _ordered = self.inner.sync_lock.lock().await;
        let connection = self.connection_handle().await.map_err(E::from)?;
        let previous = self
            .inner
            .watched_files
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        // Without an initial proof, a failed or dropped capture leaves no way
        // to discover files deleted before retry. A fresh server must reindex.
        let mut initial = InitialSnapshot(previous.is_none().then_some(connection.as_ref()));
        let update = prepare(previous).await?;
        if !update.changes.is_empty() {
            connection.supersede_all_push_diagnostics();
            connection
                .notify(
                    "workspace/didChangeWatchedFiles",
                    json!({ "changes": update.changes }),
                )
                .await
                .map_err(E::from)?;
            self.inner
                .open_docs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .note_sent();
        }
        if let Some(current) = update.current {
            *self
                .inner
                .watched_files
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some(std::sync::Arc::new(current));
        }
        initial.0 = None;
        Ok(())
    }
}

struct InitialSnapshot<'a>(Option<&'a crate::transport::JsonRpcConnection>);

impl Drop for InitialSnapshot<'_> {
    fn drop(&mut self) {
        if let Some(connection) = self.0 {
            connection.retire(
                "Initial watched-file snapshot did not complete; retry with a fresh LSP session",
            );
        }
    }
}

fn changed_files(
    previous: &BTreeMap<String, String>,
    current: &BTreeMap<String, String>,
    walked: &dyn Fn(&str) -> bool,
    unchanged: impl Fn(&str, &str, &str) -> bool,
) -> Vec<(String, u8)> {
    let mut changes = Vec::new();
    for (path, stamp) in current {
        match previous.get(path) {
            None => changes.push((path.clone(), CREATED)),
            Some(before) if before != stamp && !unchanged(path, before, stamp) => {
                changes.push((path.clone(), CHANGED));
            }
            Some(_) => {}
        }
    }
    for path in previous.keys() {
        if walked(path) && !current.contains_key(path) {
            changes.push((path.clone(), DELETED));
        }
    }
    changes
}

#[cfg(test)]
mod tests;
