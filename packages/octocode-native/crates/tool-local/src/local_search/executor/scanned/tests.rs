//! Tests verifying `WalkSnapshot` watch reuse in `scan_in` preserves exact
//! `Walked` ignore-file, nested-repository, and staleness invariants without
//! re-statting every directory for ignore files.
use super::*;
use octocode_runtime_base::execution::cancel::NeverCancel;
use serde_json::json;

#[test]
fn replayed_walk_snapshot_preserves_ignore_watches_and_detects_gitignore_edits() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("src/nested")).expect("dirs");
    std::fs::create_dir(root.join(".git")).expect("git marker");
    std::fs::write(root.join(".gitignore"), "ignored.rs\n").expect("root gitignore");
    std::fs::write(root.join("src/.ignore"), "local_ignored.rs\n").expect("nested ignore");
    std::fs::write(
        root.join("ignored.rs"),
        "pub fn f_ignored() { let needle = 99; }\n",
    )
    .expect("ignored");
    std::fs::write(
        root.join("src/local_ignored.rs"),
        "pub fn f_local_ignored() { let needle = 98; }\n",
    )
    .expect("local ignored");
    for idx in 0..12 {
        std::fs::write(
            root.join("src/nested").join(format!("f_{idx:02}.rs")),
            format!(
                "pub fn f_{idx:02}() {{\n    let needle = \"{idx:02}-padding-for-pagination-window\";\n}}\n"
            ),
        )
        .expect("source");
    }
    octocode_engine::stamp::settle_written_so_far();

    let (paths, security) = octocode_runtime_base::test_support::simple_policy(root);
    let query_first: LocalSearchQuery = serde_json::from_value(json!({
        "path": root,
        "matchString": ["needle"]
    }))
    .expect("query 1");

    // Prime the shared WalkSnapshot memo on the first search.
    crate::local_search::execute_local_search(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &query_first,
        &paths,
        &security,
        &NeverCancel,
        Some(700),
    )
    .expect("first search");

    // Second search with a distinct term replays the cached WalkSnapshot and
    // builds its Walked watch set directly from the proven snapshot.
    let query_replayed: LocalSearchQuery = serde_json::from_value(json!({
        "path": root,
        "matchString": ["pub fn f_"],
        "sort": {"by": "path", "order": "asc"}
    }))
    .expect("query replayed");

    let replayed = scan_query(&query_replayed, &paths, &NeverCancel, (Some(700), None))
        .expect("replayed scan_query");
    let walked = replayed
        .reusable
        .as_ref()
        .expect("fresh scan over replayed WalkSnapshot still produces reusable Walked");
    assert!(!walked.untracked);
    assert!(!walked.oversize);

    let canonical_root = std::fs::canonicalize(root).expect("canonical root");
    assert!(
        walked.entries.contains(&canonical_root.join(".gitignore")),
        "replayed Walked must watch root .gitignore: {:?}",
        walked.entries
    );
    assert!(
        walked.entries.contains(&canonical_root.join("src/.ignore")),
        "replayed Walked must watch nested src/.ignore: {:?}",
        walked.entries
    );

    // Issue page 1 via execute_local_search (replaying WalkSnapshot and storing the scan),
    // then mutate `.gitignore` in place and verify page 2 detects the change cleanly.
    let page_one = crate::local_search::execute_local_search(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &query_replayed,
        &paths,
        &security,
        &NeverCancel,
        Some(700),
    )
    .expect("page 1");
    let page_one_json = serde_json::to_value(&page_one).expect("page 1 json");
    assert_eq!(page_one_json["pagination"]["total"], 12);
    let snapshot_id = page_one
        .source_snapshot
        .expect("paged result issues a snapshot id");

    std::fs::write(root.join(".gitignore"), "# unignored\n").expect("edit gitignore");

    let page_two_query: LocalSearchQuery = serde_json::from_value(json!({
        "path": root,
        "matchString": ["pub fn f_"],
        "sort": {"by": "path", "order": "asc"},
        "scanOffset": 1,
        "snapshot": snapshot_id
    }))
    .expect("page 2 query");

    let stale = crate::local_search::execute_local_search(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &page_two_query,
        &paths,
        &security,
        &NeverCancel,
        Some(700),
    )
    .expect_err("editing .gitignore must invalidate the stored scan");
    assert_eq!(stale.code, ErrorCode::StaleSnapshot);
}
