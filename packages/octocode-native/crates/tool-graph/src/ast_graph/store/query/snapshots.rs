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
mod tests {
    use super::super::*;
    use super::*;
    use octocode_runtime_base::execution::cancel::NeverCancel;
    use octocode_runtime_base::test_support::workspace_policy;
    use std::sync::Arc;

    #[test]
    fn export_pages_share_tables_but_keep_readers_and_budgets_local() {
        let (dir, _) = selective_tests::fixture();
        octocode_engine::stamp::settle_written_so_far();
        let options = QueryOptions {
            op: "witnesses".into(),
            workspace: Some(dir.0.clone()),
            snapshots: Some(Arc::new(SnapshotReads::new("test-policy".into()))),
            ..Default::default()
        };
        let paths = workspace_policy(&dir.0);
        let first = load::load(&options, &paths, &NeverCancel).unwrap();
        let second = load::load(&options, &paths, &NeverCancel).unwrap();
        assert!(
            std::ptr::eq(&*first.t, &*second.t),
            "export pages must reuse the immutable tables"
        );
        assert!(!std::ptr::eq(
            first.selective.as_ref().unwrap(),
            second.selective.as_ref().unwrap()
        ));
    }

    #[test]
    fn retained_reads_match_uncached_pages_across_modes_and_budgets() {
        let (dir, _) = selective_tests::fixture();
        octocode_engine::stamp::settle_written_so_far();
        let snapshots = Arc::new(SnapshotReads::new("policy".into()));
        let paths = workspace_policy(&dir.0);
        for op in [
            "witnesses",
            "unresolved",
            "symbols",
            "callers",
            "stats",
            "find",
        ] {
            for (offset, budget, provenance) in
                [(0, 4096, false), (9, 2048, true), (3, 8192, false)]
            {
                let options = QueryOptions {
                    op: op.into(),
                    target: Some(if op == "callers" { "fn0000" } else { "code.ts" }.into()),
                    workspace: Some(dir.0.clone()),
                    snapshots: Some(snapshots.clone()),
                    offset: Some(offset),
                    limit: Some(7),
                    response_window: Some(budget),
                    include_provenance: provenance,
                    ..Default::default()
                };
                let shared = query(&options, &paths);
                let plain = query(
                    &QueryOptions {
                        snapshots: None,
                        ..options
                    },
                    &paths,
                );
                assert_eq!(shared.class, plain.class, "{op}");
                assert_eq!(shared.value, plain.value, "{op}/{offset}/{budget}");
                if offset != 0 && op != "find" {
                    assert_eq!(
                        shared.validation["decodedNodes"], 0,
                        "{op}: {}",
                        shared.validation
                    );
                }
            }
        }
    }

    #[test]
    fn retained_reads_recheck_policy_freshness_manifest_and_snapshot_bytes() {
        let (dir, graph) = selective_tests::fixture();
        octocode_engine::stamp::settle_written_so_far();
        let options = QueryOptions {
            op: "witnesses".into(),
            workspace: Some(dir.0.clone()),
            snapshots: Some(Arc::new(SnapshotReads::new("policy".into()))),
            limit: Some(7),
            check_freshness: true,
            ..Default::default()
        };
        let paths = workspace_policy(&dir.0);
        let first = load::load(&options, &paths, &NeverCancel).unwrap();
        let manifest_path = graph.parent().unwrap().join(MANIFEST_FILE);
        let mut manifest: Value =
            serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
        manifest["cacheTest"] = json!("different manifest, same graph digest");
        std::fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        octocode_engine::stamp::settle_written_so_far();
        let changed = load::load(&options, &paths, &NeverCancel).unwrap();
        assert!(!std::ptr::eq(&*first.t, &*changed.t));
        dir.write("app/new.ts", "export const added = 1;");
        let fresh = query(&options, &paths);
        assert_eq!(fresh.value["freshness"]["fresh"], false, "{}", fresh.value);
        let outside = octocode_runtime_base::test_support::Fixture::new();
        let denied = query(
            &QueryOptions {
                graph: Some(graph.to_string_lossy().into_owned()),
                ..options.clone()
            },
            &workspace_policy(&outside.0),
        );
        assert!(!matches!(
            denied.class,
            ExitClass::Success | ExitClass::Empty
        ));
        let bytes = std::fs::read(&graph).unwrap();
        let (offset, length) = selective_tests::section(&bytes, b"WITN");
        let mut corrupt = bytes;
        corrupt[offset + length - 1] ^= 0xff;
        let modified = std::fs::metadata(&graph).unwrap().modified().unwrap();
        std::fs::write(&graph, corrupt).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&graph)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
        let failed = query(&options, &paths);
        assert_eq!(
            failed.value["errorCode"], "snapshotIncompatible",
            "{}",
            failed.value
        );
    }

    #[test]
    fn clearing_releases_retention_without_invalidating_an_active_reader() {
        let (dir, _) = selective_tests::fixture();
        octocode_engine::stamp::settle_written_so_far();
        let snapshots = Arc::new(SnapshotReads::new("policy".into()));
        let options = QueryOptions {
            op: "symbols".into(),
            workspace: Some(dir.0.clone()),
            snapshots: Some(snapshots.clone()),
            ..Default::default()
        };
        let paths = workspace_policy(&dir.0);
        let first = load::load(&options, &paths, &NeverCancel).unwrap();
        let Tables::Shared(held) = &first.t else {
            panic!("retained fixture")
        };
        let charged = held._reservation.bytes();
        assert!(charged >= held.tables.selective_weight());
        snapshots.clear_memory();
        assert_eq!(
            held._reservation.bytes(),
            charged,
            "active borrowers remain charged after eviction"
        );
        let next = load::load(&options, &paths, &NeverCancel).unwrap();
        assert!(!std::ptr::eq(&*first.t, &*next.t));
        assert_eq!(first.t.nodes.len(), next.t.nodes.len());
        struct Cancelled;
        impl CancellationCheck for Cancelled {
            fn check(&self) -> Result<(), String> {
                Err("cancelled".into())
            }
        }
        assert!(load::load(&options, &paths, &Cancelled).is_err());
    }
}
