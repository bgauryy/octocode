//! A request walks its scope for what it needs, once: a fresh answer that
//! issues no continuation and watches no files walks it for the text scan
//! alone; a references page that issues one pins the rows it leaves, not
//! the scope, so neither it nor its continuation fingerprints the scope;
//! and the text scan resolves its root once, not each matched file.

use super::*;
use crate::lsp_search::scope::probe::{Work, measure};
use std::sync::Arc;

/// Run one `references` page under a work probe.
async fn counted(
    pool: &LspClientPool,
    root: &Path,
    execution: &crate::lsp_search::LspExecutionConfig,
    row: serde_json::Value,
    budget: Option<usize>,
) -> (serde_json::Value, Arc<Work>) {
    let paths = octocode_runtime_base::test_support::workspace_policy(root);
    let work = Arc::new(Work::default());
    let query = serde_json::from_value(row).expect("query");
    let result = measure(
        &work,
        crate::lsp_search::execute(
            query,
            &octocode_runtime_base::execution::cancel::NeverCancel,
            pool,
            &paths,
            execution,
            budget,
            crate::lsp_search::test_answers(),
        ),
    )
    .await
    .expect("page");
    assert_ne!(result["status"], "error", "{result}");
    (result, work)
}

fn references(root: &Path) -> serde_json::Value {
    serde_json::json!({
        "operation": "references", "path": root.join("a.ts").to_string_lossy(),
        "symbolName": "target", "line": 1, "workspaceRoot": root.to_string_lossy()
    })
}

/// A one-page fresh answer proves no revision for anyone: it walks the scope
/// for no fingerprint, and resolves the text scan's root once whatever
/// number of files matched.
#[test]
fn a_one_page_fresh_answer_walks_no_fingerprint() {
    if !require_node() {
        return;
    }
    let (_dir, root, execution) = importer_fixture_of(&[("f", 3)]);
    tokio::runtime::Runtime::new().expect("rt").block_on(async {
        let pool = fake_server_pool();
        let (row, work) = counted(&pool, &root, &execution, references(&root), None).await;
        assert!(row.get("next").is_none(), "{row}");
        assert_eq!(Work::get(&work.walks), 0, "no continuation, no watcher");
        assert_eq!(Work::get(&work.text_scans), 1, "one text scan");
        assert_eq!(Work::get(&work.canonicalized), 1, "the scan's root alone");
    });
}

/// A references page that issues a continuation pins the rows it leaves
/// (`locations::snapshots`), not the scope: neither it nor the continuation
/// page fingerprints the scope.
#[test]
fn a_references_walk_fingerprints_no_scope() {
    if !require_node() {
        return;
    }
    let (_dir, root, execution) = importer_fixture();
    tokio::runtime::Runtime::new().expect("rt").block_on(async {
        let pool = fake_server_pool();
        let (first, work) = counted(&pool, &root, &execution, references(&root), Some(2000)).await;
        assert_eq!(Work::get(&work.walks), 0, "the issuing page");
        assert_eq!(Work::get(&work.canonicalized), 1, "the scan's root alone");
        let next = next_row(&first, "nextImporterWindow")
            .or_else(|| next_row(&first, "nextPage"))
            .expect("a continuation");
        let (_, work) = counted(&pool, &root, &execution, next, Some(2000)).await;
        assert_eq!(Work::get(&work.walks), 0, "the continuation page");
    });
}

/// A scope file written while page 1 runs, in a way that leaves the rows
/// page 1 did not serve as they were, keeps the walk: the next page serves
/// those rows (a restart would list them alike) instead of refusing.
#[test]
fn a_file_written_while_page_one_runs_keeps_its_unchanged_rows() {
    if !require_node() {
        return;
    }
    let editing = IMPORTER_SERVER.replace(
        "case 'textDocument/references': {",
        "case 'textDocument/references': {\n      require('fs').appendFileSync(root + '/f001.ts', '// edited\\n');",
    );
    assert_ne!(editing, IMPORTER_SERVER, "the hook is in the server");
    let (_dir, root, execution) = importer_fixture_serving(&[("f", IMPORTERS)], &editing);
    tokio::runtime::Runtime::new().expect("rt").block_on(async {
        let pool = fake_server_pool();
        let (first, _) = counted(&pool, &root, &execution, references(&root), Some(2000)).await;
        let next = first
            .pointer("/next/nextPage/input/queries/0")
            .cloned()
            .expect("a continuation");
        let paths = octocode_runtime_base::test_support::workspace_policy(&root);
        let page = crate::lsp_search::execute(
            serde_json::from_value(next).expect("query"),
            &octocode_runtime_base::execution::cancel::NeverCancel,
            &pool,
            &paths,
            &execution,
            Some(2000),
            crate::lsp_search::test_answers(),
        )
        .await
        .expect("page");
        assert!(page.get("errorCode").is_none(), "{page}");
        let served = |row: &serde_json::Value| {
            octocode_runtime_base::test_support::checks::location_rows(row)
                .iter()
                .map(std::string::ToString::to_string)
                .collect::<std::collections::HashSet<_>>()
        };
        assert!(
            served(&first).is_disjoint(&served(&page)),
            "no row twice: {first} / {page}"
        );
    });
}

/// Once the scope is settled, repeating a fresh answer walks nothing: the
/// server's answer and the importer scan are all that is left of the request,
/// and the rows are the same. A new importer written between the two reaches
/// the third answer, by the stamp of its directory.
#[test]
fn a_repeated_fresh_answer_walks_nothing_and_a_new_importer_is_found() {
    if !require_node() {
        return;
    }
    let (_dir, root, execution) = importer_fixture_of(&[("f", 3)]);
    octocode_engine::stamp::settle_written_so_far();
    tokio::runtime::Runtime::new().expect("rt").block_on(async {
        let pool = fake_server_pool();
        let (first, work) = counted(&pool, &root, &execution, references(&root), None).await;
        assert_eq!(Work::get(&work.text_scans), 1, "the first answer walks");
        let (again, work) = counted(&pool, &root, &execution, references(&root), None).await;
        assert_eq!(Work::get(&work.text_scans), 0, "{again}");
        assert_eq!(again, first);

        std::fs::write(
            root.join("f900.ts"),
            "import { target } from './a';\ntarget();\n",
        )
        .expect("new importer");
        let (grown, work) = counted(&pool, &root, &execution, references(&root), None).await;
        assert_eq!(Work::get(&work.text_scans), 1, "its directory changed");
        assert!(lists_path(&grown, "f900.ts"), "{grown}");
    });
}
