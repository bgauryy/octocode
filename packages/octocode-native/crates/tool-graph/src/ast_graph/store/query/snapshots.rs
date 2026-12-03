//! Runtime-owned reuse of authenticated immutable export tables. Readers and
//! all projection/page budgets remain local to each query. Evidence and
//! topology tables are shared independently; point lookups stay selective.
use super::super::format::{GraphTables, SnapshotReader};
use octocode_engine::memory::MEMORY;
use octocode_engine::stamp::{Link, Proof};
use octocode_io::memo::{MemoryBudget, PinnedShared, SharedCharge};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_tools_shared::page_memo::{PageMemo, Proven, Turn};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

pub struct SnapshotReads {
    policy: String,
    budget: &'static MemoryBudget,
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
            // Decoded tables a later query reuses: none with caching off.
            tables: PageMemo::reusable(),
        }
    }

    pub fn clear_memory(&self) {
        self.tables.clear();
    }

    /// Pin and validate the current tables of `key`; stale entries are evicted.
    fn current(&self, key: &str) -> Option<PinnedShared<Cached>> {
        self.tables.try_current_with(key, &self.policy, |value| {
            SharedCharge::try_pin(value, |cached| &cached.charge)
        })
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
        let mode = match operation {
            "witnesses" => "witnesses",
            "unresolved" => "unresolved",
            _ => "topology",
        };
        // Full manifest identity includes source root, config and analysis
        // provenance; equal graph bytes alone do not make scopes identical.
        let key =
            octocode_runtime_base::digest::json_sha256(&json!([self.policy, dir, manifest, mode]));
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
        let table_bytes = tables.selective_weight();
        let meta_bytes = proof.weight();
        let overhead = meta_bytes
            .saturating_add(key.len())
            .saturating_add(self.policy.len());
        if table_bytes.saturating_add(overhead) > self.budget.limit() {
            return Ok(tables.into());
        }
        let Some(reservation) = self.budget.reserve(table_bytes) else {
            return Ok(tables.into());
        };
        let pinned = reservation
            .into_pinned_shared(|charge| Cached { tables, charge }, |cached| &cached.charge);
        self.tables.put_proven(
            key,
            self.policy.clone(),
            meta_bytes,
            proof,
            Arc::clone(pinned.arc()),
        );
        drop(leading);
        Ok(Tables::Shared(pinned))
    }
}

pub(super) struct Cached {
    tables: GraphTables,
    charge: SharedCharge,
}

pub(super) enum Tables {
    Owned(Box<GraphTables>),
    Shared(PinnedShared<Cached>),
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
impl SnapshotReads {
    pub(super) fn with_budget(policy: String, budget: &'static MemoryBudget) -> Self {
        Self {
            policy,
            budget,
            tables: PageMemo::with_budget(budget),
        }
    }
}

#[cfg(test)]
mod tests;
