use std::sync::Arc;

use octocode_engine::types::IgnorePolicy;
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::security::ContentSecurity;
use octocode_runtime_base::test_support::{Fixture, workspace_policy};
use octocode_tools_shared::workspace_walk::{ObtainedSnapshot, current_snapshot, obtain_snapshot};

use super::SNAPSHOT_OBTAINS;
use crate::ast_graph::graph::{GraphScan, build_graph};
use crate::ast_graph::types::DiagnosticCode;

#[test]
fn directory_graph_build_partitions_facts_and_markup_from_one_shared_snapshot() {
    let dir = Fixture::new();
    dir.write("src/entry.ts", "export const entry = 1;\n");
    dir.write(
        "App.vue",
        "<template><div/></template>\n<script setup lang=\"ts\">\nimport { entry } from './src/entry';\nconsole.log(entry);\n</script>\n",
    );
    dir.write(
        "page.html",
        "<script type=\"module\">import { entry } from './src/entry';</script>\n",
    );
    let root = dir.0.as_path().canonicalize().expect("canonical root");
    let paths = workspace_policy(&root);

    // Advance the thread's settle clock so `obtain_snapshot` records `Proven<WalkSnapshot>`.
    octocode_engine::stamp::settle_written_so_far();

    assert!(
        current_snapshot(&root, &paths, IgnorePolicy::default(), true, &[]).is_none(),
        "snapshot memo starts cold for fresh fixture"
    );

    let before = SNAPSHOT_OBTAINS.with(std::cell::Cell::get);
    let built = build_graph(
        &GraphScan {
            root: root.clone(),
            ..Default::default()
        },
        &paths,
        &ContentSecurity::new(),
        &NeverCancel,
    )
    .expect("graph builds");
    let delta = SNAPSHOT_OBTAINS.with(std::cell::Cell::get) - before;
    assert_eq!(
        delta, 1,
        "one build_graph must call obtain_snapshot once, not walk twice"
    );
    assert!(built.facts.contains_key("src/entry.ts"));
    assert!(built.facts.contains_key("App.vue"));
    assert!(!built.markup_not_linked.contains_key("vue"));
    assert_eq!(
        built.markup_not_linked.get("html"),
        Some(&1),
        "script-bearing markup partitioned from the same snapshot: {:?}",
        built.markup_not_linked
    );
    assert!(
        built.diagnostics.iter().any(|diag| {
            diag.code == DiagnosticCode::UnlinkedPathImport
                && diag.file == "page.html"
                && diag.target.as_deref() == Some("src/entry.ts")
        }),
        "markup script import linked against scanned fact file: {:?}",
        built.diagnostics
    );

    let cached = current_snapshot(&root, &paths, IgnorePolicy::default(), true, &[])
        .expect("settled graph scan populates workspace_walk::SNAPSHOTS");
    let reused = obtain_snapshot(&root, &paths, IgnorePolicy::default(), true, &[], &|| false)
        .expect("obtain_snapshot");
    match reused {
        ObtainedSnapshot::Replayed(shared) => {
            assert!(
                Arc::ptr_eq(&cached, &shared),
                "follow-up workspace_walk consumer reuses the exact snapshot Arc"
            );
        }
        ObtainedSnapshot::Walked(_) => {
            panic!("expected Replayed snapshot after settled graph scan")
        }
    }
}

#[test]
fn snapshot_walk_populates_exact_file_sizes_for_lpt_scheduling() {
    let dir = Fixture::new();
    let small = "export const s = 1;\n";
    let large = format!("export const big = \"{}\";\n", "x".repeat(8192));
    dir.write("src/small.ts", small);
    dir.write("src/large.ts", &large);
    let root = dir.0.as_path().canonicalize().expect("canonical root");
    let paths = workspace_policy(&root);
    let scan = GraphScan {
        root: root.clone(),
        ..Default::default()
    };
    let options = super::scan_options(&scan, &root, &paths);
    let discovery = crate::ast_graph::walk_scope::build_admission(&paths, &root);
    let registry = octocode_syntax::signatures::languages::RegistryView::installed();

    let (walk, _, _) = super::walk_graph_and_markup_from_snapshot(
        &scan,
        &options,
        &root,
        &paths,
        &discovery,
        &|| false,
        |err| octocode_runtime_base::response::result::ToolError::graph_scan(&err, &NeverCancel),
        registry,
    )
    .expect("snapshot walk succeeds");

    let sizes: std::collections::BTreeMap<&str, Option<i64>> = walk
        .entries
        .iter()
        .map(|entry| (entry.relative_path.as_str(), entry.size))
        .collect();
    assert_eq!(
        sizes.get("src/small.ts").copied().flatten(),
        Some(i64::try_from(small.len()).unwrap()),
        "small file size must be populated: {sizes:?}"
    );
    assert_eq!(
        sizes.get("src/large.ts").copied().flatten(),
        Some(i64::try_from(large.len()).unwrap()),
        "large file size must be populated for largest_first scheduling: {sizes:?}"
    );
}
