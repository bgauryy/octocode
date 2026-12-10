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
        for (offset, budget, provenance) in [(0, 4096, false), (9, 2048, true), (3, 8192, false)] {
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
    let charged = held.charge.bytes();
    assert_eq!(charged, held.tables.selective_weight());
    assert!(held.charge.is_pinned());
    snapshots.clear_memory();
    assert_eq!(
        held.charge.bytes(),
        charged,
        "active borrowers remain charged after eviction"
    );
    assert!(held.charge.is_pinned());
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

fn fixture_over_half_mib(tag: &str) -> octocode_runtime_base::test_support::Fixture {
    use crate::ast_graph::store::{IngestOptions, ingest};
    use octocode_runtime_base::security::ContentSecurity;

    let dir = octocode_runtime_base::test_support::Fixture::new();
    let pad = "a".repeat(1200);
    let source = (0..143)
        .map(|index| {
            format!("export function {tag}_{pad}_{index:04}() {{ return {tag}_{pad}_0000(); }}\n")
        })
        .collect::<String>();
    dir.write("app/code.ts", &source);
    let out = ingest(
        &IngestOptions {
            path: dir.0.join("app"),
            workspace: Some(dir.0.to_path_buf()),
            ..Default::default()
        },
        &workspace_policy(&dir.0),
        &ContentSecurity::new(),
        &NeverCancel,
        None,
    );
    assert_eq!(out.class, ExitClass::Success, "{}", out.value);
    dir
}

#[test]
fn snapshot_over_half_budget_stays_retained_with_single_charge_and_evicts_when_idle() {
    let dir1 = fixture_over_half_mib("snap1");
    let dir2 = fixture_over_half_mib("snap2");
    octocode_engine::stamp::settle_written_so_far();

    let budget = octocode_tools_shared::page_memo::test_budget!(1 << 20);
    let snapshots = Arc::new(SnapshotReads::with_budget("v1-policy".into(), budget));
    let paths1 = workspace_policy(&dir1.0);
    let options1 = QueryOptions {
        op: "symbols".into(),
        workspace: Some(dir1.0.clone()),
        snapshots: Some(snapshots.clone()),
        ..Default::default()
    };

    let first = load::load(&options1, &paths1, &NeverCancel).unwrap();
    let weight1 = first.t.selective_weight();
    assert!(
        weight1 > budget.limit() / 2 && weight1 <= 740 * 1024,
        "expected snapshot 1 between 512 KiB and 740 KiB, got {weight1}"
    );
    let second = load::load(&options1, &paths1, &NeverCancel).unwrap();
    assert!(
        std::ptr::eq(&*first.t, &*second.t),
        "call 2 must hit Tables::Shared for a >50% budget snapshot (no 2x self-eviction)"
    );
    assert!(
        matches!(&second.t, Tables::Shared(_)),
        "call 2 must serve Tables::Shared"
    );
    assert!(
        budget.used() <= 750 * 1024,
        "expected 1x accounting <= 750 KiB, got {}",
        budget.used()
    );

    // Active reader 1 stays charged and pinned across clear_memory().
    drop(second);
    snapshots.clear_memory();
    assert!(
        budget.used() >= weight1 && budget.reserved() >= weight1,
        "active reader 1 must stay charged and pinned across clear_memory(): used={}, reserved={}",
        budget.used(),
        budget.reserved()
    );

    // Re-populate snapshot 1 in memo, drop all active readers so it becomes idle,
    // then load snapshot 2 (~700 KiB) and verify idle snapshot 1 evicts cleanly.
    drop(first);
    assert_eq!(budget.used(), 0);
    let warm1 = load::load(&options1, &paths1, &NeverCancel).unwrap();
    assert!(matches!(&warm1.t, Tables::Shared(_)));
    drop(warm1);
    assert_eq!(
        budget.reserved(),
        0,
        "idle retained snapshot must leave reserved == 0"
    );
    assert!(budget.used() >= weight1);

    let paths2 = workspace_policy(&dir2.0);
    let options2 = QueryOptions {
        op: "symbols".into(),
        workspace: Some(dir2.0.clone()),
        snapshots: Some(snapshots.clone()),
        ..Default::default()
    };
    let loaded2 = load::load(&options2, &paths2, &NeverCancel).unwrap();
    assert!(matches!(&loaded2.t, Tables::Shared(_)));
    assert!(
        budget.used() <= 750 * 1024,
        "snapshot 2 must evict idle snapshot 1 cleanly: used={}",
        budget.used()
    );

    // While snapshot 2 stays pinned (>50% of 1 MiB budget), loading snapshot 1
    // must miss the memo (proving snapshot 1 was evicted) and fall back to Owned.
    let miss_while_pinned = load::load(&options1, &paths1, &NeverCancel).unwrap();
    assert!(
        matches!(&miss_while_pinned.t, Tables::Owned(_)),
        "evicted snapshot 1 must miss memo while snapshot 2 pins the budget"
    );
    drop(miss_while_pinned);
    drop(loaded2);

    let reloaded1 = load::load(&options1, &paths1, &NeverCancel).unwrap();
    assert!(matches!(&reloaded1.t, Tables::Shared(_)));
}

#[test]
fn concurrent_readers_share_one_flight_per_snapshot_and_load_disjoint_snapshots() {
    let (dir_a, _) = selective_tests::fixture();
    let (dir_b, _) = selective_tests::fixture();
    octocode_engine::stamp::settle_written_so_far();

    let budget = octocode_tools_shared::page_memo::test_budget!(4 << 20);
    let snapshots = Arc::new(SnapshotReads::with_budget("flight-policy".into(), budget));
    let paths_a = workspace_policy(&dir_a.0);
    let paths_b = workspace_policy(&dir_b.0);
    let gate = Arc::new(std::sync::Barrier::new(8));

    let ptrs = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for worker in 0..8usize {
            let snapshots = Arc::clone(&snapshots);
            let gate = Arc::clone(&gate);
            let dir = if worker < 4 {
                dir_a.0.clone()
            } else {
                dir_b.0.clone()
            };
            let paths = if worker < 4 { &paths_a } else { &paths_b };
            // Each reader settles what this thread settled: a snapshot
            // published within the real settle window is still settled.
            let settled = octocode_engine::stamp::settled_through();
            handles.push(scope.spawn(move || {
                gate.wait();
                let options = QueryOptions {
                    op: "symbols".into(),
                    workspace: Some(dir),
                    snapshots: Some(snapshots),
                    ..Default::default()
                };
                octocode_engine::stamp::with_settled_through(settled, || {
                    let loaded = load::load(&options, paths, &NeverCancel).unwrap();
                    assert!(matches!(&loaded.t, Tables::Shared(_)));
                    (worker < 4, &*loaded.t as *const GraphTables as usize)
                })
            }));
        }
        handles
            .into_iter()
            .map(|h| h.join().expect("reader thread"))
            .collect::<Vec<_>>()
    });

    let a_ptrs: std::collections::BTreeSet<_> = ptrs
        .iter()
        .filter(|(is_a, _)| *is_a)
        .map(|(_, p)| *p)
        .collect();
    let b_ptrs: std::collections::BTreeSet<_> = ptrs
        .iter()
        .filter(|(is_a, _)| !*is_a)
        .map(|(_, p)| *p)
        .collect();
    assert_eq!(
        a_ptrs.len(),
        1,
        "all readers of snapshot A share one decoded table"
    );
    assert_eq!(
        b_ptrs.len(),
        1,
        "all readers of snapshot B share one decoded table"
    );
    assert_ne!(a_ptrs, b_ptrs);
    assert_eq!(budget.reserved(), 0, "all reader pins released on drop");
}

/// A point lookup after a query retained the snapshot's topology answers
/// from it, reading no lookup sections, and answers alike.
#[test]
fn point_lookups_answer_from_retained_topology() {
    let (dir, _) = selective_tests::fixture();
    octocode_engine::stamp::settle_written_so_far();
    let snapshots = Arc::new(SnapshotReads::new("point-policy".into()));
    let paths = workspace_policy(&dir.0);
    let options = |op: &str| QueryOptions {
        op: op.into(),
        target: Some("fn0001".into()),
        workspace: Some(dir.0.clone()),
        snapshots: Some(snapshots.clone()),
        ..Default::default()
    };
    let topology = load::load(&options("callers"), &paths, &NeverCancel).unwrap();
    let point = load::load(&options("find"), &paths, &NeverCancel).unwrap();
    assert!(std::ptr::eq(&*topology.t, &*point.t));
    assert!(!point.selective.as_ref().unwrap().borrow().is_point());
    let shared = query(&options("find"), &paths);
    let plain = query(
        &QueryOptions {
            snapshots: None,
            ..options("find")
        },
        &paths,
    );
    assert_eq!(shared.value, plain.value);
}

/// A retained snapshot's edge sites are counted once: a later query of it
/// reads no witnesses for them.
#[test]
fn retained_tables_keep_their_edge_sites() {
    let (dir, _) = selective_tests::fixture();
    octocode_engine::stamp::settle_written_so_far();
    let options = QueryOptions {
        op: "stats".into(),
        workspace: Some(dir.0.clone()),
        snapshots: Some(Arc::new(SnapshotReads::new("sites-policy".into()))),
        ..Default::default()
    };
    let paths = workspace_policy(&dir.0);
    let read = |graph: &Graph| {
        graph
            .selective
            .as_ref()
            .map(|reader| reader.borrow().bytes_read)
    };
    let first = load::load(&options, &paths, &NeverCancel).unwrap();
    let before = read(&first);
    assert!(first.sites(&NeverCancel).is_ok());
    assert_ne!(read(&first), before, "the first query reads its witnesses");
    let second = load::load(&options, &paths, &NeverCancel).unwrap();
    assert!(
        std::ptr::eq(&*first.t, &*second.t),
        "the tables are retained"
    );
    let before = read(&second);
    assert!(second.sites(&NeverCancel).is_ok());
    assert_eq!(read(&second), before, "a later query reads no witnesses");
}

/// Readers of one settled snapshot share its verified layout: a query
/// opening it copies no section or block directory.
#[test]
fn readers_of_a_snapshot_share_its_verified_layout() {
    let (dir, _) = selective_tests::fixture();
    octocode_engine::stamp::settle_written_so_far();
    let options = QueryOptions {
        op: "stats".into(),
        workspace: Some(dir.0.clone()),
        ..Default::default()
    };
    let paths = workspace_policy(&dir.0);
    let first = load::load(&options, &paths, &NeverCancel).unwrap();
    let second = load::load(&options, &paths, &NeverCancel).unwrap();
    let (first, second) = (first.selective.unwrap(), second.selective.unwrap());
    assert!(first.borrow().shares_layout(&second.borrow()));
}

/// Key ids order nodes as their key strings do, so a sort compares ids.
#[test]
fn key_ids_order_nodes_as_their_keys() {
    let (dir, _) = selective_tests::fixture();
    let options = QueryOptions {
        op: "stats".into(),
        workspace: Some(dir.0.clone()),
        ..Default::default()
    };
    let graph = load::load(&options, &workspace_policy(&dir.0), &NeverCancel).unwrap();
    let mut by_id = graph.t.node_ids().collect::<Vec<_>>();
    by_id.sort_by(|a, b| graph.key_order(*a, *b));
    let mut by_text = by_id.clone();
    by_text.sort_by(|a, b| graph.key(*a).cmp(graph.key(*b)));
    assert!(by_id.len() > 1);
    assert_eq!(by_id, by_text);
}

/// A declaration and its origins are read once per snapshot: a later
/// query renders them from the catalog and record blocks the first reader
/// kept, reading no `SRCE`, `SRCO` or `DECL` bytes, and answers alike.
#[test]
fn a_second_declaration_render_reads_no_source_or_declaration_blocks() {
    let (dir, _) = selective_tests::fixture();
    octocode_engine::stamp::settle_written_so_far();
    let paths = workspace_policy(&dir.0);
    let options = QueryOptions {
        op: "node".into(),
        target: Some("code.ts#fn0257".into()),
        workspace: Some(dir.0.clone()),
        include_provenance: true,
        ..Default::default()
    };
    let read = |tag: &str, reads: &[(String, u64)]| reads.iter().any(|(read, _)| read == tag);
    let (first, reads) = super::super::super::format::reads_during(|| query(&options, &paths));
    assert_eq!(first.class, ExitClass::Success, "{}", first.value);
    for tag in ["SRCE", "SRCO", "DECL"] {
        assert!(read(tag, &reads), "the first render reads {tag}: {reads:?}");
    }
    let (second, reads) = super::super::super::format::reads_during(|| query(&options, &paths));
    assert_eq!(second.value, first.value);
    for tag in ["SRCE", "SRCO", "DECL"] {
        assert!(
            !read(tag, &reads),
            "a later render reads no {tag}: {reads:?}"
        );
    }
}
