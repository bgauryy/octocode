//! End-to-end `graphBuild` + paged `graphQuery` continuation walks through
//! `ToolRuntime` at tight `responseChars`: every cursor resolves cleanly,
//! every page satisfies the output contract, no row is duplicated, and the
//! reconstructed union matches the unpaged query rows.

use crate::support::{self, Workspace, call, row_data};
use serde_json::{Value, json};

const MODULE_COUNT: usize = 32;

fn write_graph_fixture(workspace: &Workspace) {
    workspace.write(
        "package.json",
        "{\n  \"name\": \"graph-walk-fixture\",\n  \"version\": \"1.0.0\",\n  \"type\": \"module\"\n}\n",
    );
    workspace.write(
        "src/core.ts",
        "export function sharedKernel(input: number): number {\n  return input + 1;\n}\n",
    );
    for idx in 0..MODULE_COUNT {
        workspace.write(
            &format!("src/feature_{idx:02}.ts"),
            format!(
                "import {{ sharedKernel }} from './core.js';\n\nexport function computeFeature{idx:02}(seed: number): number {{\n  return sharedKernel(seed + {idx});\n}}\n\nexport function formatFeature{idx:02}(seed: number): string {{\n  return String(computeFeature{idx:02}(seed));\n}}\n"
            ),
        );
    }
}

fn node_row_ids(output: &Value) -> Vec<String> {
    output["results"][0]["data"]["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            row["id"]
                .as_str()
                .unwrap_or_else(|| panic!("expected node id in row: {row}"))
                .to_owned()
        })
        .collect()
}

fn dependent_row_keys(output: &Value) -> Vec<String> {
    let data = &output["results"][0]["data"];
    let shared_target = data
        .pointer("/shared/target")
        .and_then(Value::as_str)
        .unwrap_or_default();
    data["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            if let Some(id) = row["id"].as_str() {
                return id.to_owned();
            }
            let file = row["path"]
                .as_str()
                .or_else(|| row["file"].as_str())
                .or_else(|| data.pointer("/shared/path").and_then(Value::as_str))
                .unwrap_or_else(|| panic!("expected dependent path in row: {row} / {data}"));
            let line = row["line"]
                .as_u64()
                .or_else(|| {
                    row.pointer("/sourceRange/startLine")
                        .and_then(Value::as_u64)
                })
                .unwrap_or(0);
            format!("{file}:{line}:{shared_target}")
        })
        .collect()
}

#[tokio::test]
async fn graph_build_and_paged_graph_query_walks_reconstruct_all_rows_without_loss_or_duplicates() {
    let workspace = Workspace::new();
    write_graph_fixture(&workspace);
    let runtime = workspace.runtime(&[("OCTOCODE_STORAGE_MODE", "persistent".to_owned())]);

    let built = call(&runtime, "graphBuild", json!({ "path": "." }))
        .await
        .expect("graphBuild succeeds");
    let receipt = row_data(&built);
    assert!(
        receipt
            .pointer("/scan/filesScanned")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            >= (MODULE_COUNT + 1) as u64,
        "unexpected graphBuild receipt: {receipt}"
    );

    // 1. Paged `symbols` walk at small `responseChars` vs unpaged full query.
    let full_symbols_outcome = call(
        &runtime,
        "graphQuery",
        json!({
            "queries": [{
                "operation": "symbols",
                "path": ".",
                "kind": "symbol",
                "limit": 200
            }],
            "responseChars": 50_000
        }),
    )
    .await
    .expect("unpaged symbols graphQuery");
    let mut expected_symbols = node_row_ids(&full_symbols_outcome.structured_content.into_value());
    assert!(
        expected_symbols.len() >= MODULE_COUNT * 2,
        "expected exported symbols from every fixture module, got {}",
        expected_symbols.len()
    );
    expected_symbols.sort();

    let paged_symbols = support::walk(
        &runtime,
        "graphQuery",
        json!({
            "queries": [{
                "operation": "symbols",
                "path": ".",
                "kind": "symbol",
                "limit": 200
            }],
            "responseChars": 650
        }),
        node_row_ids,
    )
    .await;
    assert!(
        paged_symbols.queries.len() >= 3,
        "expected multi-page cursor walk for symbols, got {} call(s): {:?}",
        paged_symbols.queries.len(),
        paged_symbols.queries
    );
    for follow_up in paged_symbols.queries.iter().skip(1) {
        support::assert_cursor_only(follow_up);
    }
    let mut walked_symbols = paged_symbols.rows;
    walked_symbols.sort();
    assert_eq!(walked_symbols, expected_symbols);

    // 2. Paged `find` walk at small `responseChars` vs unpaged full query.
    let full_find_outcome = call(
        &runtime,
        "graphQuery",
        json!({
            "queries": [{
                "operation": "find",
                "path": ".",
                "target": "computeFeature",
                "limit": 100
            }],
            "responseChars": 50_000
        }),
    )
    .await
    .expect("unpaged find graphQuery");
    let mut expected_find = node_row_ids(&full_find_outcome.structured_content.into_value());
    assert_eq!(expected_find.len(), MODULE_COUNT);
    expected_find.sort();

    let paged_find = support::walk(
        &runtime,
        "graphQuery",
        json!({
            "queries": [{
                "operation": "find",
                "path": ".",
                "target": "computeFeature",
                "limit": 100
            }],
            "responseChars": 550
        }),
        node_row_ids,
    )
    .await;
    assert!(
        paged_find.queries.len() >= 3,
        "expected multi-page cursor walk for find, got {} call(s): {:?}",
        paged_find.queries.len(),
        paged_find.queries
    );
    for follow_up in paged_find.queries.iter().skip(1) {
        support::assert_cursor_only(follow_up);
    }
    let mut walked_find = paged_find.rows;
    walked_find.sort();
    assert_eq!(walked_find, expected_find);

    // 3. Paged `dependents` walk on `src/core.ts` at small `responseChars`.
    let full_dependents_outcome = call(
        &runtime,
        "graphQuery",
        json!({
            "queries": [{
                "operation": "dependents",
                "path": ".",
                "target": "src/core.ts",
                "limit": 100
            }],
            "responseChars": 50_000
        }),
    )
    .await
    .expect("unpaged dependents graphQuery");
    let mut expected_dependents =
        dependent_row_keys(&full_dependents_outcome.structured_content.into_value());
    assert!(
        expected_dependents.len() >= MODULE_COUNT,
        "expected every feature module to depend on src/core.ts, got {}",
        expected_dependents.len()
    );
    expected_dependents.sort();

    let paged_dependents = support::walk(
        &runtime,
        "graphQuery",
        json!({
            "queries": [{
                "operation": "dependents",
                "path": ".",
                "target": "src/core.ts",
                "limit": 100
            }],
            "responseChars": 600
        }),
        dependent_row_keys,
    )
    .await;
    assert!(
        paged_dependents.queries.len() >= 3,
        "expected multi-page cursor walk for dependents, got {} call(s): {:?}",
        paged_dependents.queries.len(),
        paged_dependents.queries
    );
    for follow_up in paged_dependents.queries.iter().skip(1) {
        support::assert_cursor_only(follow_up);
    }
    let mut walked_dependents = paged_dependents.rows;
    walked_dependents.sort();
    assert_eq!(walked_dependents, expected_dependents);

    runtime.close().await;
}
