//! Runtime-owned reuse of authenticated immutable export tables. Readers and
//! all projection/page budgets remain local to each query. Evidence and
//! topology tables are shared independently; point lookups stay selective.
use super::super::format::{FormatError, GraphTables, SnapshotReader};
use octocode_engine::memory::{
    MEMORY, PROCESS_MEMORY, ProcessMemoryEnvelope, ProcessMemoryGuard, try_reserve_process_bytes,
};
use octocode_engine::stamp::{Link, Proof};
use octocode_io::memo::{MemoryBudget, PinnedShared, Reservation, SharedCharge};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_tools_shared::page_memo::{PageMemo, Proven, Turn};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

pub struct SnapshotReads {
    policy: String,
    budget: &'static MemoryBudget,
    envelope: Option<&'static ProcessMemoryEnvelope>,
    tables: PageMemo<Proven<Cached>>,
}

impl std::fmt::Debug for SnapshotReads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SnapshotReads").finish_non_exhaustive()
    }
}

impl SnapshotReads {
    pub fn new(policy: String) -> Self {
        Self {
            policy,
            budget: &MEMORY,
            envelope: Some(&PROCESS_MEMORY),
            // Decoded tables a later query reuses: none with caching off.
            tables: PageMemo::reusable(),
        }
    }

    fn reserve_envelope(&self, bytes: usize) -> Option<ProcessMemoryGuard<'static>> {
        let envelope = self.envelope?;
        if std::ptr::eq(envelope, &PROCESS_MEMORY) {
            try_reserve_process_bytes(bytes)
        } else {
            envelope.try_reserve(bytes)
        }
    }

    pub fn clear_memory(&self) {
        self.tables.clear();
    }

    /// Pin and validate the current tables of `key`; stale entries are evicted.
    fn current(&self, key: &str) -> Option<PinnedShared<Cached>> {
        let hit = self.tables.try_current_with(key, &self.policy, |value| {
            SharedCharge::try_pin(value, |cached| &cached.charge)
        })?;
        if hit.verify.holds() {
            Some(hit)
        } else {
            drop(hit);
            self.tables.evict(key);
            None
        }
    }

    fn mode(operation: &str) -> &'static str {
        match operation {
            "witnesses" => "witnesses",
            "unresolved" => "unresolved",
            _ => "topology",
        }
    }

    /// The tables' key: the snapshot directory, its graph digest and build
    /// identity. The proof of an entry covers the manifest's own bytes, so
    /// an edited manifest is a miss without hashing it whole per query.
    fn key(&self, dir: &Path, manifest: &Value, mode: &str) -> String {
        octocode_runtime_base::digest::json_sha256(&json!([
            self.policy,
            dir,
            manifest["graph"]["sha256"],
            manifest["buildIdentity"],
            mode
        ]))
    }

    /// The snapshot's topology when an earlier query or reuse check retained
    /// it: a point lookup answers from it instead of reading its lookup
    /// sections. None is decoded here.
    pub(in crate::ast_graph::store) fn retained_topology(
        &self,
        dir: &Path,
        manifest: &Value,
    ) -> Option<Tables> {
        self.current(&self.key(dir, manifest, "topology"))
            .map(Tables::Shared)
    }

    /// Pre-populates the topology cache for a freshly-published snapshot in
    /// `dir`, avoiding even the first post-build disk decode when the memory
    /// budget and process envelope have room. Still guarded by a `Proof` +
    /// unsettled byte digest check over `graph.bin` and `manifest.json` so any
    /// later edit, same-tick tamper, or deletion evicts it.
    pub(in crate::ast_graph::store) fn seed_topology(
        &self,
        dir: &Path,
        manifest: &Value,
        tables: GraphTables,
    ) {
        let key = self.key(dir, manifest, "topology");
        let graph_path = dir.join(super::GRAPH_FILE);
        let manifest_path = dir.join(super::MANIFEST_FILE);
        let graph_limit = crate::ast_graph::limits::LIMITS.snapshot_bytes as u64;
        let Some((proof, verify)) = super::super::snapshots::SnapshotVerify::capture_files(&[
            (&graph_path, None, graph_limit),
            (&manifest_path, None, 16 * 1024 * 1024),
        ]) else {
            return;
        };
        let _ = self.store_tables(key, proof, verify, tables);
    }

    /// Retains `tables` under `key`, `proof`, and `verify` when the memory
    /// budget and process envelope have room; falls back to transient `Owned`
    /// tables otherwise.
    fn store_tables(
        &self,
        key: String,
        proof: Proof,
        verify: super::super::snapshots::SnapshotVerify,
        tables: GraphTables,
    ) -> Tables {
        let table_bytes = tables.selective_weight();
        let meta_bytes = proof.weight().saturating_add(verify.weight());
        let overhead = meta_bytes
            .saturating_add(key.len())
            .saturating_add(self.policy.len());
        if table_bytes.saturating_add(overhead) > self.budget.limit() {
            return Tables::owned(tables, self.reserve_envelope(table_bytes));
        }
        // Active work already borrows its overlap from this budget. One
        // reservation admits the table against both limits without charging
        // it twice during the handoff from transient to retained storage.
        let Some(reservation) = self.budget.reserve(table_bytes) else {
            return Tables::owned(tables, self.reserve_envelope(table_bytes));
        };
        let budget = self.budget;
        let pinned = reservation.into_pinned_shared(
            |charge| Cached {
                tables,
                charge,
                budget,
                verify,
                sites: std::sync::OnceLock::new(),
            },
            |cached| &cached.charge,
        );
        self.tables.put_proven(
            key,
            self.policy.clone(),
            meta_bytes,
            proof,
            Arc::clone(pinned.arc()),
        );
        Tables::Shared(pinned)
    }

    /// The tables `operation` reads of the snapshot in `dir`: retained ones
    /// while their proof holds, else decoded through `reader` and retained
    /// when the budget has room. graphBuild's reuse check reads topology
    /// here too, so a query and a reuse check share one copy.
    pub(in crate::ast_graph::store) fn read(
        &self,
        dir: &Path,
        manifest: &Value,
        operation: &str,
        reader: &mut SnapshotReader,
        cancel: &dyn CancellationCheck,
    ) -> Result<Tables, FormatError> {
        cancel.check()?;
        let mode = Self::mode(operation);
        let key = self.key(dir, manifest, mode);
        let leading = loop {
            cancel.check()?;
            if let Some(hit) = self.current(&key) {
                if mode != "topology" {
                    reader.resume_evidence(&hit.tables)?;
                }
                return Ok(Tables::Shared(hit));
            }
            match self.tables.turn(&key, &|| cancel.check().is_err()) {
                Turn::Landed => continue,
                Turn::Lead(leading) => break Some(leading),
                Turn::Stopped => {
                    cancel.check()?;
                    break None;
                }
            }
        };
        // Published snapshots are atomically renamed into place and verified
        // against `manifest["graph"]["sha256"]` on open, so we capture their
        // `(size, mtime, ctime, inode)` stamps without a settle-window delay
        // (eliminating post-build re-decodes). While unsettled, `SnapshotVerify`
        // also checks file SHA-256 on hit so coarse-clock same-tick tampering
        // cannot bypass `Proof::holds()`.
        let graph_path = dir.join(super::GRAPH_FILE);
        let manifest_path = dir.join(super::MANIFEST_FILE);
        let proof = Proof::capture(
            [graph_path.clone(), manifest_path.clone()],
            Link::Follow,
            None,
        );
        // Reserve transient decode bytes against the process envelope so
        // concurrent `ingestJobs` and `SnapshotReads` coordinate before decode.
        let decode_estimate = usize::try_from(manifest["graph"]["bytes"].as_u64().unwrap_or(0))
            .unwrap_or(0)
            .min(self.budget.limit());
        let decode_guard = self.reserve_envelope(decode_estimate);
        let tables = if mode == "topology" {
            reader.topology_tables(cancel)?
        } else {
            reader.evidence_tables(mode == "witnesses", cancel)?
        };
        drop(decode_guard);
        cancel.check()?;
        let table_bytes = tables.selective_weight();
        let graph_limit = crate::ast_graph::limits::LIMITS.snapshot_bytes as u64;
        let Some((proof, verify)) = proof.and_then(|proof| {
            let verify = super::super::snapshots::SnapshotVerify::from_proof(
                proof.clone(),
                &[
                    (&graph_path, None, graph_limit),
                    (&manifest_path, None, 16 * 1024 * 1024),
                ],
            )?;
            Some((proof, verify))
        }) else {
            return Ok(Tables::owned(tables, self.reserve_envelope(table_bytes)));
        };
        let stored = self.store_tables(key, proof, verify, tables);
        drop(leading);
        Ok(stored)
    }
}

pub(in crate::ast_graph::store) struct Cached {
    tables: GraphTables,
    charge: SharedCharge,
    budget: &'static MemoryBudget,
    verify: super::super::snapshots::SnapshotVerify,
    /// Each edge's witness occurrences, counted by the first query that
    /// needs them and kept with the tables, under their key and proof, while
    /// the budget holds them.
    sites: std::sync::OnceLock<(Arc<super::sites::Sites>, Reservation<'static>)>,
}

pub(in crate::ast_graph::store) struct OwnedTables {
    tables: GraphTables,
    _process: Option<ProcessMemoryGuard<'static>>,
}

pub(in crate::ast_graph::store) enum Tables {
    Owned(Box<OwnedTables>),
    Shared(PinnedShared<Cached>),
}
impl Tables {
    fn owned(tables: GraphTables, process: Option<ProcessMemoryGuard<'static>>) -> Self {
        Self::Owned(Box::new(OwnedTables {
            tables,
            _process: process,
        }))
    }

    /// The edge sites kept with shared tables.
    pub(super) fn kept_sites(&self) -> Option<Arc<super::sites::Sites>> {
        match self {
            Self::Shared(cached) => cached.sites.get().map(|(sites, _)| Arc::clone(sites)),
            Self::Owned(_) => None,
        }
    }

    /// Keeps `sites` with shared tables when the budget has room: every
    /// later query of the snapshot reads them instead of its witnesses.
    pub(super) fn keep_sites(&self, sites: &Arc<super::sites::Sites>) {
        if let Self::Shared(cached) = self
            && cached.sites.get().is_none()
        {
            let weight = sites.weight();
            if let Some(reservation) = cached.budget.reserve(weight) {
                // A concurrent query kept its own first: this one's reservation
                // is released with it.
                let _ = cached.sites.set((Arc::clone(sites), reservation));
            }
        }
    }
}

impl Default for Tables {
    fn default() -> Self {
        GraphTables::default().into()
    }
}
impl From<GraphTables> for Tables {
    fn from(tables: GraphTables) -> Self {
        Self::owned(tables, None)
    }
}
impl std::ops::Deref for Tables {
    type Target = GraphTables;
    fn deref(&self) -> &GraphTables {
        match self {
            Self::Owned(owned) => &owned.tables,
            Self::Shared(cached) => &cached.tables,
        }
    }
}
// Test fixtures construct owned tables and then change their topology.
#[cfg(test)]
impl std::ops::DerefMut for Tables {
    fn deref_mut(&mut self) -> &mut GraphTables {
        match self {
            Self::Owned(owned) => &mut owned.tables,
            Self::Shared(_) => panic!("shared export tables are immutable"),
        }
    }
}

#[cfg(test)]
impl SnapshotReads {
    pub(super) fn with_budget(policy: String, budget: &'static MemoryBudget) -> Self {
        Self {
            policy,
            budget,
            envelope: None,
            tables: PageMemo::with_budget(budget),
        }
    }

    pub(super) fn with_envelope(
        policy: String,
        budget: &'static MemoryBudget,
        envelope: &'static ProcessMemoryEnvelope,
    ) -> Self {
        Self {
            policy,
            budget,
            envelope: Some(envelope),
            tables: PageMemo::with_budget(budget),
        }
    }
}

#[cfg(test)]
mod tests;
