//! Document synchronization: the `didOpen` → `didChange` → `didClose`
//! lifecycle, and keeping open documents in line with their files.

use super::open_documents::{ContentDigest, DiskCheck, OpenDocuments, Synced, content_digest};
use super::project_loads::{PendingLoad, project_key};
use super::{
    CallId, DocumentSetWriteGuard, NativeLspClient, OPEN_READY_TIMEOUT_MS, OPEN_SETTLE_MS,
};
use crate::transport::{JsonRpcConnection, Readiness};
use crate::uri::path_to_uri;
use octocode_engine::error::{Error, Result};
use octocode_engine::stamp::SourceStamp;
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

/// RAII state machine for `sync_document`: rolls back a reserved version if
/// dropped before the notification enters the ordered writer queue, commits
/// the new version and LRU eviction synchronously at the enqueue boundary,
/// and issues a best-effort `didClose` for any evicted document if dropped
/// after enqueue before `notify_close` finishes.
enum SyncState {
    PreEnqueue { prior_synced: Option<Synced> },
    Enqueued { evicted: Option<String> },
    Done,
}

struct SyncRollbackGuard<'a> {
    open_docs: &'a std::sync::Mutex<OpenDocuments>,
    connection: &'a JsonRpcConnection,
    uri: &'a str,
    version: i32,
    state: SyncState,
}

impl<'a> SyncRollbackGuard<'a> {
    fn new(
        open_docs: &'a std::sync::Mutex<OpenDocuments>,
        connection: &'a JsonRpcConnection,
        uri: &'a str,
        version: i32,
        prior_synced: Option<Synced>,
    ) -> Self {
        Self {
            open_docs,
            connection,
            uri,
            version,
            state: SyncState::PreEnqueue { prior_synced },
        }
    }

    /// Commit at the writer enqueue boundary: records the new synced state and
    /// computes any LRU eviction so `open_docs` matches the exact ordered
    /// stream enqueued to server stdin.
    fn commit(&mut self, file_path: &str, digest: ContentDigest, stamp: Option<SourceStamp>) {
        if matches!(self.state, SyncState::PreEnqueue { .. }) {
            let evicted = self
                .open_docs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .commit_record(self.uri, self.version, file_path, digest, stamp);
            self.state = SyncState::Enqueued { evicted };
        }
    }

    /// Take any evicted URI to close asynchronously, disarming drop cleanup.
    fn finish_evicted(&mut self) -> Option<String> {
        match std::mem::replace(&mut self.state, SyncState::Done) {
            SyncState::Enqueued { evicted } => evicted,
            SyncState::PreEnqueue { prior_synced } => {
                self.open_docs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .rollback_with_synced(self.uri, self.version, prior_synced);
                None
            }
            SyncState::Done => None,
        }
    }
}

impl Drop for SyncRollbackGuard<'_> {
    fn drop(&mut self) {
        match std::mem::replace(&mut self.state, SyncState::Done) {
            SyncState::PreEnqueue { prior_synced } => {
                self.open_docs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .rollback_with_synced(self.uri, self.version, prior_synced);
            }
            SyncState::Enqueued {
                evicted: Some(evicted_uri),
            } => {
                self.connection.clear_push_diagnostics(&evicted_uri);
                self.connection.try_notify(
                    "textDocument/didClose",
                    json!({ "textDocument": { "uri": evicted_uri } }),
                );
            }
            SyncState::Enqueued { evicted: None } | SyncState::Done => {}
        }
    }
}

/// `didClose` for `uri`, dropping its push diagnostics first.
async fn notify_close(connection: &JsonRpcConnection, uri: &str) -> Result<()> {
    connection.clear_push_diagnostics(uri);
    connection
        .notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": uri } }),
        )
        .await
}

impl NativeLspClient {
    /// Sync a document's in-memory content to the server, honoring the LSP
    /// document lifecycle: the FIRST sync of a URI sends `textDocument/didOpen`
    /// (version 1); a later sync of changed content sends
    /// `textDocument/didChange` with an incremented version and a
    /// full-document content change, and a sync of the content the server
    /// already holds sends nothing. Re-sending
    /// `didOpen` is ignored or rejected by many servers and can make
    /// changed content resolve against the stale original.
    pub async fn open_document(&self, file_path: String, content: &str) -> Result<()> {
        self.sync_document_with_stamp(&file_path, content, None)
            .await
    }

    /// [`Self::open_document`] recording `stamp` (the file's settled stamp
    /// taken before reading `content`) so subsequent open-document checks skip
    /// re-reading unchanged files.
    pub async fn open_document_stamped(
        &self,
        file_path: String,
        content: &str,
        stamp: Option<SourceStamp>,
    ) -> Result<()> {
        self.sync_document_with_stamp(&file_path, content, stamp)
            .await
    }

    /// Document contents this client has sent the server (every `didOpen`
    /// and `didChange`, and each file event), a count that only grows: an answer asked before
    /// the count last moved may predate text the server now holds, such as
    /// files a project load reads only once they are open.
    #[must_use]
    pub fn documents_sent(&self) -> u64 {
        self.inner
            .open_docs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .sends()
    }

    /// [`Self::open_document`], then — once per open document: at its first
    /// `didOpen`, or at the first call here for a document
    /// [`Self::open_document`] opened without the wait — wait for any project
    /// load the open triggered to go idle before returning. Servers like `typescript-language-server` start
    /// loading the project only after a `didOpen` (`$/progress begin` arrives
    /// ~100 ms later); querying immediately races that load and returns
    /// incomplete references. `settle_ms` bounds how long to wait for such a
    /// wave to start (default [`OPEN_SETTLE_MS`]) and `timeout_ms` bounds the
    /// whole wait (default [`OPEN_READY_TIMEOUT_MS`]), as does the caller's
    /// deadline ([`Self::load_deadline`]).
    ///
    /// The settle is owed once per project (see `project_loads.rs`): not
    /// for a later file of a project whose first open already waited, and
    /// not on top of a startup readiness wait that confirmed the project
    /// loaded (`progressIdle`). Without it, only progress already under way
    /// when the open was written is drained. An explicit `settle_ms` follows
    /// the same rule.
    ///
    /// Returns how the wait ended, and `None` for a document whose wait
    /// completed.
    /// A wait that was owed nothing (no settle, and no progress under way)
    /// confirmed nothing itself, so it reports the client's startup readiness
    /// instead of [`Readiness::SilentServer`]: a confirmed load stays
    /// [`Readiness::ProgressIdle`]. A timed-out load still owes a wait on the next call.
    pub async fn open_document_and_wait(
        &self,
        file_path: String,
        content: &str,
        settle_ms: Option<u32>,
        timeout_ms: Option<u32>,
    ) -> Result<Option<Readiness>> {
        self.open_document_and_wait_stamped(file_path, content, None, settle_ms, timeout_ms)
            .await
    }

    /// [`Self::open_document_and_wait`] recording an initial settled `stamp`.
    pub async fn open_document_and_wait_stamped(
        &self,
        file_path: String,
        content: &str,
        stamp: Option<SourceStamp>,
        settle_ms: Option<u32>,
        timeout_ms: Option<u32>,
    ) -> Result<Option<Readiness>> {
        let _activity = self.lease();
        let observed = self.inner.progress.subscribe();
        let begins = self.inner.progress.begins();
        self.sync_document_with_stamp(&file_path, content, stamp)
            .await?;
        let uri = path_to_uri(&file_path)?;
        if !self
            .inner
            .open_docs
            .lock()
            .map_err(|_| Error::new("open_docs lock poisoned"))?
            .wait_owed(&uri)
        {
            return Ok(None);
        }
        let pending = PendingLoad::start(
            &self.inner.project_loads,
            &self.inner.progress,
            project_key(&file_path),
            begins,
        );
        let settle_ms = if pending.is_none() || self.readiness() == Some(Readiness::ProgressIdle) {
            0
        } else {
            self.settle_ms(u64::from(settle_ms.unwrap_or(OPEN_SETTLE_MS)))
        };
        let timeout_ms = u64::from(timeout_ms.unwrap_or(OPEN_READY_TIMEOUT_MS));
        let timeout_ms = self.load_deadline().map_or(timeout_ms, |deadline| {
            timeout_ms.min(self.inner.clock.millis_until(deadline))
        });
        let readiness = self
            .inner
            .progress
            .wait_until_idle_after(observed, settle_ms, timeout_ms)
            .await;
        if let Some(pending) = pending {
            pending.finish(readiness);
        }
        if readiness != Readiness::Timeout {
            self.inner
                .open_docs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .mark_waited(&uri);
        }
        let owed_nothing = settle_ms == 0 && readiness == Readiness::SilentServer;
        let reported = owed_nothing
            .then(|| self.readiness())
            .flatten()
            .unwrap_or(readiness);
        Ok(Some(reported))
    }

    /// Sync `content` for `file_path`: nothing is sent when the server
    /// already holds it. Commits the reserved version at the writer-queue
    /// enqueue boundary and rolls back on pre-enqueue cancellation/error.
    async fn sync_document_with_stamp(
        &self,
        file_path: &str,
        content: &str,
        stamp: Option<SourceStamp>,
    ) -> Result<()> {
        let uri = path_to_uri(file_path)?;
        // Lock-free warm fast-path: if the server connection is alive, no
        // `close_document` is in flight, and `open_docs` already holds this
        // exact stamp or content digest, return without acquiring `sync_lock`
        // or `connection`.
        let precomputed_digest =
            if self.is_alive_fast() && self.inner.in_flight_closes.load(Ordering::SeqCst) == 0 {
                let mut open_docs = self
                    .inner
                    .open_docs
                    .lock()
                    .map_err(|_| Error::new("open_docs lock poisoned"))?;
                if self.inner.in_flight_closes.load(Ordering::SeqCst) != 0 {
                    None
                } else if let Some(stamp) = stamp
                    && open_docs
                        .unchanged_by_stamp(&uri, stamp, content.len())
                        .is_some()
                {
                    return Ok(());
                } else {
                    let digest = content_digest(content);
                    if open_docs.unchanged(&uri, digest).is_some() {
                        if let Some(stamp) = stamp {
                            open_docs.stamp(&uri, digest, Some(stamp));
                        }
                        return Ok(());
                    }
                    Some(digest)
                }
            } else {
                None
            };

        let file_path = file_path.to_owned();
        let _activity = self.lease();
        // Held from version reservation until the notification is written:
        // two concurrent syncs of one document must reach the server in
        // version order (never `didChange v2` before `didOpen v1`).
        let _ordered = self.inner.sync_lock.lock().await;

        // Acquire the connection FIRST: if the client isn't started this fails
        // without mutating `open_docs`, so a doc is never marked open when its
        // didOpen/didChange was never actually sent.
        let connection = self.connection_handle().await?;
        // The server resolves this document's project setup now (at its
        // first `didOpen`): the baseline for noticing a later change.
        self.observe_project_config(Path::new(&file_path));
        // Content the server already holds is not sent again: a resync would
        // make the server re-analyze an unchanged document (and drop its
        // diagnostics) on every request.
        let digest = precomputed_digest.unwrap_or_else(|| content_digest(content));
        if self
            .inner
            .open_docs
            .lock()
            .map_err(|_| Error::new("open_docs lock poisoned"))?
            .unchanged(&uri, digest)
            .is_some()
        {
            if let Some(stamp) = stamp {
                self.inner
                    .open_docs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .stamp(&uri, digest, Some(stamp));
            }
            return Ok(());
        }
        // A content sync supersedes the push diagnostics of the prior
        // document version: the next diagnostic read waits for a fresh
        // publish, and falls back to them only when none comes (a server
        // that publishes only when its diagnostics change keeps silent).
        connection.supersede_push_diagnostics(&uri);

        // Decide didOpen-vs-didChange and reserve the version under the lock,
        // without evicting LRU yet. `SyncRollbackGuard` commits the version
        // and LRU eviction synchronously when the frame enters the writer
        // queue, and rolls back if this future is dropped or errors before
        // enqueue.
        let (next_version, prior_synced) = {
            let mut open_docs = self
                .inner
                .open_docs
                .lock()
                .map_err(|_| Error::new("open_docs lock poisoned"))?;
            open_docs.reserve_version(&uri)
        };
        let mut guard = SyncRollbackGuard::new(
            &self.inner.open_docs,
            &connection,
            &uri,
            next_version,
            prior_synced,
        );

        let (method, params) = if next_version == 1 {
            let extension = format!(
                ".{}",
                octocode_engine::text::extension_of(&file_path, true, "")
            );
            let language_id = self
                .inner
                .config
                .document_language_ids
                .get(&extension)
                .cloned()
                .or_else(|| crate::config::detect_language_id(&file_path))
                .or_else(|| self.inner.config.language_id.clone())
                .unwrap_or_else(|| "plaintext".to_owned());
            (
                "textDocument/didOpen",
                json!({
                    "textDocument": {
                        "uri": uri,
                        "languageId": language_id,
                        "version": next_version,
                        "text": content
                    }
                }),
            )
        } else {
            (
                "textDocument/didChange",
                json!({
                    "textDocument": { "uri": uri, "version": next_version },
                    "contentChanges": [{ "text": content }]
                }),
            )
        };

        let notification = connection
            .notify_with_enqueue_hook(method, params, || {
                guard.commit(&file_path, digest, stamp);
            })
            .await;

        let evicted = guard.finish_evicted();
        // Close the document the cap evicted (if any) so both our bookkeeping
        // and the server's document set stay bounded. Best-effort: a stopped or
        // wedged connection makes this moot, and it must not mask the primary
        // notification result.
        if let Some(evicted_uri) = evicted {
            let _ = notify_close(&connection, &evicted_uri).await;
        }
        notification
    }

    fn observe_project_config(&self, path: &Path) {
        let mut project_config = self
            .inner
            .project_config
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        project_config.observe(path);
    }

    /// Whether a project config file the server reads (`compile_commands.json`,
    /// `compile_flags.txt`, `.clangd`) was created, changed or deleted in a
    /// directory it resolved a document through since it first looked there.
    /// The server keeps the setup it saw until it is replaced, so the pool
    /// replaces a changed-under client once it is idle. Always `false` for a
    /// server that re-reads its own configuration.
    pub(crate) async fn project_config_changed(&self) -> bool {
        let watch = {
            let watch = self
                .inner
                .project_config
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !watch.is_active() {
                return false;
            }
            watch.clone()
        };
        let changed = tokio::task::spawn_blocking(move || watch.changed())
            .await
            .unwrap_or(false);
        if changed {
            self.inner
                .project_loads
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clear();
        }
        changed
    }

    /// Bring only `uri` (if currently open) back in line with disk: used by
    /// `textDocument/documentSymbol` so direct callers still observe disk edits
    /// on the target document (at most 1 stat) without scanning every other
    /// open document.
    pub(super) async fn sync_open_document_uri_for(
        &self,
        call: Option<CallId>,
        uri: &str,
    ) -> Result<()> {
        let id = call.map(CallId::get);
        if id.is_some_and(|id| self.inner.documents_checked_for.contains(id)) {
            return Ok(());
        }
        let Some(synced) = self
            .inner
            .open_docs
            .lock()
            .map_err(|_| Error::new("open_docs lock poisoned"))?
            .synced_for(uri)
        else {
            return Ok(());
        };
        let _activity = self.lease();
        let target_uri = uri.to_owned();
        let check = tokio::task::spawn_blocking(move || DiskCheck::of(target_uri, synced))
            .await
            .map_err(|error| Error::new(format!("open document check failed: {error}")))?;
        let Some(check) = check else {
            return Ok(());
        };
        let stamp_update = match check {
            DiskCheck::Same { uri, digest, stamp } => Some((uri, digest, stamp)),
            DiskCheck::Changed {
                uri,
                path,
                content,
                stamp,
            } => {
                self.sync_document_with_stamp(&path, &content, stamp)
                    .await?;
                Some((uri, content_digest(&content), stamp))
            }
            DiskCheck::Gone { uri } => {
                self.close_document(&uri).await?;
                None
            }
        };
        if let Some((uri, digest, stamp)) = stamp_update {
            self.inner
                .open_docs
                .lock()
                .map_err(|_| Error::new("open_docs lock poisoned"))?
                .stamp(&uri, digest, stamp);
        }
        Ok(())
    }

    /// [`Self::sync_open_documents`] at the first request of `call` (every
    /// request outside a call): within one call files do not change, and a
    /// document the call itself synced holds the text it read.
    pub(super) async fn sync_open_documents_for(&self, call: Option<CallId>) -> Result<()> {
        let id = call.map(CallId::get);
        if id.is_some_and(|id| self.inner.documents_checked_for.contains(id)) {
            return Ok(());
        }
        self.sync_open_documents().await?;
        if let Some(id) = id {
            self.inner.documents_checked_for.record(id);
        }
        Ok(())
    }

    /// Bring every open document back in line with its file before a
    /// request. The server answers from an open document's synced text, not
    /// from disk, so a file edited after it was opened would otherwise keep
    /// answering with its old lines whichever document the request names. A
    /// document whose settled stamp still matches is not read; a changed one
    /// is re-synced (`didChange`); one whose file is gone or unreadable is
    /// closed, so the server reads the disk again.
    pub(super) async fn sync_open_documents(&self) -> Result<()> {
        let synced = self
            .inner
            .open_docs
            .lock()
            .map_err(|_| Error::new("open_docs lock poisoned"))?
            .synced();
        if synced.is_empty() {
            return Ok(());
        }
        let _activity = self.lease();
        let checks = tokio::task::spawn_blocking(move || {
            synced
                .into_iter()
                .filter_map(|(uri, synced)| DiskCheck::of(uri, synced))
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|error| Error::new(format!("open document check failed: {error}")))?;
        let mut stamps_to_apply = Vec::new();
        for check in checks {
            match check {
                DiskCheck::Same { uri, digest, stamp } => {
                    stamps_to_apply.push((uri, digest, stamp));
                }
                DiskCheck::Changed {
                    uri,
                    path,
                    content,
                    stamp,
                } => {
                    self.sync_document_with_stamp(&path, &content, stamp)
                        .await?;
                    stamps_to_apply.push((uri, content_digest(&content), stamp));
                }
                DiskCheck::Gone { uri } => {
                    self.close_document(&uri).await?;
                }
            }
        }
        if !stamps_to_apply.is_empty() {
            let mut open_docs = self
                .inner
                .open_docs
                .lock()
                .map_err(|_| Error::new("open_docs lock poisoned"))?;
            for (uri, digest, stamp) in stamps_to_apply {
                open_docs.stamp(&uri, digest, stamp);
            }
        }
        Ok(())
    }

    /// Close every open document after acquiring exclusive access to the
    /// open-document set. A server that scopes a workspace-wide query by the
    /// first document it holds open (`typescript-language-server` asks
    /// tsserver for the projects of that file) then holds only what the
    /// caller opens next.
    pub async fn close_all_documents(&self) -> Result<()> {
        let guard = self.exclusive_document_set().await;
        self.close_all_documents_exclusive(&guard).await
    }

    /// Close every open document while already holding an exclusive
    /// [`DocumentSetWriteGuard`].
    pub async fn close_all_documents_exclusive(
        &self,
        _guard: &DocumentSetWriteGuard,
    ) -> Result<()> {
        let uris = self
            .inner
            .open_docs
            .lock()
            .map_err(|_| Error::new("open_docs lock poisoned"))?
            .uris();
        for uri in uris {
            self.close_document(&uri).await?;
        }
        Ok(())
    }

    /// Close the open document `uri` (its file is gone or unreadable), so
    /// the server answers from its own view of the disk again. Commits the
    /// removal from `open_docs` at the writer-queue enqueue boundary so
    /// pre-enqueue cancellation never forgets a document still open on the
    /// server.
    async fn close_document(&self, uri: &str) -> Result<()> {
        struct CloseFlight<'a>(&'a AtomicUsize);
        impl Drop for CloseFlight<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        self.inner.in_flight_closes.fetch_add(1, Ordering::SeqCst);
        let _closing = CloseFlight(&self.inner.in_flight_closes);
        let _ordered = self.inner.sync_lock.lock().await;
        let connection = self.connection_handle().await?;
        let is_open = self
            .inner
            .open_docs
            .lock()
            .map_err(|_| Error::new("open_docs lock poisoned"))?
            .version(uri)
            .is_some();
        if !is_open {
            return Ok(());
        }
        connection.clear_push_diagnostics(uri);
        connection
            .notify_with_enqueue_hook(
                "textDocument/didClose",
                json!({ "textDocument": { "uri": uri } }),
                || {
                    self.inner
                        .open_docs
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .forget(uri);
                },
            )
            .await
    }
}
