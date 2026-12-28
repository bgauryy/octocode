//! The client surface the pool manages, so the pool logic is tested against
//! a fake client while production pools [`NativeLspClient`]s.

use crate::client::NativeLspClient;
use std::future::Future;
use std::pin::Pin;

pub(super) type ClientFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

pub(super) trait PoolClient: Clone + Send + Sync + 'static {
    /// RAII lease keeping [`Self::busy`] true while held.
    type Lease: Send + 'static;

    fn alive(&self) -> ClientFuture<bool>;
    /// Lock-free liveness fast-path. Returning `false` falls back to the slow
    /// `alive().await` validation path; returning `true` asserts the client is
    /// live right now.
    fn is_alive_fast(&self) -> bool {
        false
    }
    /// Whether this client watches external project config files (e.g.
    /// `compile_commands.json` / `.clangd`) requiring async disk revalidation
    /// when idle.
    fn has_project_config_watch(&self) -> bool {
        true
    }
    /// Authoritative "in use" signal. The pool never stops a busy client: the
    /// idle timer re-arms while it is busy and LRU eviction skips it; a drain
    /// task stops it once idle if it keeps the pool over budget (a temporary
    /// overflow). It MUST therefore stay `true` for the whole
    /// of any operation holding the client — in-flight requests AND any lease
    /// held across document syncs, readiness waits, and the gaps between the
    /// requests of one multi-request walk — not only while a single request is
    /// outstanding.
    fn busy(&self) -> bool;
    /// Acquire a lease that marks this client busy until dropped.
    fn lease_guard(&self) -> Self::Lease;
    /// Memory the server tree held at its last sample; `0` when
    /// unsampled (no memory cap configured), which counts against nothing.
    fn resident_bytes(&self) -> u64;
    fn stop(&self) -> ClientFuture<()>;
    /// Same underlying client (a clone of it), not merely an equal config.
    fn same(&self, other: &Self) -> bool;
    /// A project config file the server reads once and never re-reads for a
    /// document it holds changed under it (see `lsp::project_config`): the
    /// pool replaces the server when it is idle.
    fn project_config_changed(&self) -> ClientFuture<bool>;
}

impl PoolClient for NativeLspClient {
    type Lease = crate::client::LspLease;

    fn alive(&self) -> ClientFuture<bool> {
        let client = self.clone();
        Box::pin(async move { client.is_alive().await })
    }

    fn is_alive_fast(&self) -> bool {
        self.is_alive_fast()
    }

    fn has_project_config_watch(&self) -> bool {
        self.has_project_config_watch()
    }

    fn busy(&self) -> bool {
        // Counts requests, syncs, diagnostic waits, and caller leases.
        self.is_busy()
    }

    fn lease_guard(&self) -> Self::Lease {
        self.lease()
    }

    fn resident_bytes(&self) -> u64 {
        self.last_resident_bytes()
    }

    fn stop(&self) -> ClientFuture<()> {
        let client = self.clone();
        Box::pin(async move {
            let _ = client.stop().await;
        })
    }

    fn same(&self, other: &Self) -> bool {
        self.same_client(other)
    }

    fn project_config_changed(&self) -> ClientFuture<bool> {
        let client = self.clone();
        Box::pin(async move { client.project_config_changed().await })
    }
}
