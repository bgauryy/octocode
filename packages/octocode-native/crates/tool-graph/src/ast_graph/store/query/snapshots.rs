//! Runtime-owned reuse of authenticated immutable export tables. Readers and
//! all projection/page budgets remain local to each query. Evidence and
//! topology tables are shared independently; point lookups stay selective.
use super::super::format::{GraphTables, SnapshotReader};
use octocode_engine::memory::MEMORY;
use octocode_engine::stamp::{Link, Proof};
use octocode_io::memo::Reservation;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_tools_shared::page_memo::{PageMemo, Proven};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

pub struct SnapshotReads {
    policy: String,
    tables: PageMemo<Proven<Cached>>,
    // Decoding is synchronous. One owner prevents concurrent workers from
    // allocating duplicate occurrence tables before the first can publish.
    loading: Mutex<()>,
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
            tables: PageMemo::new(),
            loading: Mutex::new(()),
        }
    }

    pub fn clear_memory(&self) {
        self.tables.clear();
    }

    /// The current tables of `key`; ones whose proof fails are evicted.
    fn current(&self, key: &str) -> Option<Arc<Cached>> {
        self.tables.current(key, &self.policy)
    }

    pub(super) fn read(
        &self,
        dir: &Path,
        manifest: &Value,
        operation: &str,
        reader: &mut SnapshotReader,
        cancel: &dyn CancellationCheck,
    ) -> Result<Tables, String> {
        cancel.check()?;
        let _loading = self.loading.lock().unwrap_or_else(PoisonError::into_inner);
        cancel.check()?;
        let mode = match operation {
            "witnesses" => "witnesses",
            "unresolved" => "unresolved",
            _ => "topology",
        };
        // Full manifest identity includes source root, config and analysis
        // provenance; equal graph bytes alone do not make scopes identical.
        let key =
            octocode_runtime_base::digest::json_sha256(&json!([self.policy, dir, manifest, mode]));
        if let Some(hit) = self.current(&key) {
            if mode != "topology" {
                reader.resume_evidence(&hit.tables)?;
            }
            return Ok(Tables::Shared(hit));
        }
        // Unknown or unsettled stamps never authorize a retained read.
        let proof = Proof::capture(
            [dir.join(super::GRAPH_FILE), dir.join(super::MANIFEST_FILE)],
            Link::Follow,
            Some(octocode_engine::stamp::settle_clock()),
        );
        let tables = if mode == "topology" {
            reader.topology_tables(cancel)?
        } else {
            reader.evidence_tables(mode == "witnesses", cancel)?
        };
        cancel.check()?;
        let Some(proof) = proof.filter(Proof::holds) else {
            return Ok(tables.into());
        };
        let weight = tables
            .selective_weight()
            .saturating_add(proof.weight())
            .saturating_add(key.len());
        // Keep a lifetime charge on the Arc as well as the memo's eviction
        // weight: eviction cannot make a still-borrowed allocation free.
        // This is conservative accounting, not a cap on transient decode RSS.
        let Some(reservation) = MEMORY.reserve(weight) else {
            return Ok(tables.into());
        };
        let value = Arc::new(Cached {
            tables,
            _reservation: reservation,
        });
        self.tables
            .put_proven(key, self.policy.clone(), weight, proof, Arc::clone(&value));
        Ok(Tables::Shared(value))
    }
}

pub(super) struct Cached {
    tables: GraphTables,
    _reservation: Reservation<'static>,
}

pub(super) enum Tables {
    Owned(Box<GraphTables>),
    Shared(Arc<Cached>),
}
impl Default for Tables {
    fn default() -> Self {
        GraphTables::default().into()
    }
}
impl From<GraphTables> for Tables {
    fn from(tables: GraphTables) -> Self {
        Self::Owned(Box::new(tables))
    }
}
impl std::ops::Deref for Tables {
    type Target = GraphTables;
    fn deref(&self) -> &GraphTables {
        match self {
            Self::Owned(tables) => tables,
            Self::Shared(cached) => &cached.tables,
        }
    }
}
// Test fixtures construct owned tables and then change their topology.
#[cfg(test)]
impl std::ops::DerefMut for Tables {
    fn deref_mut(&mut self) -> &mut GraphTables {
        match self {
            Self::Owned(tables) => tables,
            Self::Shared(_) => panic!("shared export tables are immutable"),
        }
    }
}

#[cfg(test)]
mod tests;
