//! Only readers already waiting on the same client's watch lock can share
//! its next capture. There is no reusable result after a capture begins.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::SystemTime;
use tokio::sync::OnceCell;

/// Only queued work is shared. No result is retained by the client.
#[derive(Default)]
pub struct WatchQueue {
    waiting: Mutex<BTreeMap<Arc<WatchInputs>, Weak<WatchBatch>>>,
}

/// Exact inputs to the watcher's file walk.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub struct WatchInputs {
    pub root: PathBuf,
    pub server_root: Option<PathBuf>,
    pub include: Vec<String>,
    pub cargo_caches_unloaded: bool,
    pub global_ignore: octocode_engine::search::walk::GlobalIgnore,
}

/// Digest and relative path-to-stamp map for the server snapshot.
pub type WatchFingerprint = (String, Arc<BTreeMap<String, String>>);

/// Time and proof of the filesystem observation that preceded a read.
#[derive(Clone)]
pub struct WatchCapture {
    pub observed: SystemTime,
    pub fingerprint: Option<WatchFingerprint>,
}

/// The waiters own their batch. The queue holds only a weak reference.
pub struct WatchBatch {
    queue: Arc<WatchQueue>,
    key: Arc<WatchInputs>,
    pub committed: OnceCell<Option<WatchCapture>>,
}

impl WatchQueue {
    /// Join a pending capture, or become the first reader for these inputs.
    #[must_use]
    pub fn join(self: &Arc<Self>, key: WatchInputs) -> Arc<WatchBatch> {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(batch) = waiting.get(&key).and_then(Weak::upgrade) {
            return batch;
        }
        let batch = Arc::new(WatchBatch {
            queue: Arc::clone(self),
            key: Arc::new(key),
            committed: OnceCell::new(),
        });
        waiting.insert(Arc::clone(&batch.key), Arc::downgrade(&batch));
        batch
    }
}

impl WatchBatch {
    /// Close admission while holding the watch lock, before observing
    /// any path. A later reader queues for another capture even if this
    /// one's comparison or notification is still running.
    pub fn close(&self) {
        let mut waiting = self
            .queue
            .waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if waiting
            .get(&self.key)
            .is_some_and(|current| std::ptr::eq(current.as_ptr(), self))
        {
            waiting.remove(&self.key);
        }
    }
}

impl Drop for WatchBatch {
    fn drop(&mut self) {
        // All waiters can cancel before acquiring the watch lock. Never
        // remove a later batch for the same scope.
        self.close();
    }
}
