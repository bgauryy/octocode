//! A row cut at a small page loses nothing: its window plus its walk
//! (`next.nextPage`) and every branch it offers, each walked to its end, holds
//! exactly the files and patch text the row at the default page holds,
//! each once (docs/TOOL_DATA_CONTRACT.md#executable-continuations).
use super::*;
use std::collections::BTreeMap;

/// Each file's patch text and the files listed over `rows`, in walk order.
fn joined(rows: &[Value]) -> (BTreeMap<String, String>, Vec<String>) {
    let mut patches = BTreeMap::<String, String>::new();
    let mut listed = Vec::new();
    for row in rows {
        for file in row["files"].as_array().into_iter().flatten() {
            let Some(path) = file["path"].as_str() else {
                continue;
            };
            if file
                .get("patchPagination")
                .is_none_or(|own| own["offset"] == 0)
            {
                listed.push(path.to_owned());
            }
            if let Some(text) = file["patch"].as_str() {
                patches.entry(path.to_owned()).or_default().push_str(text);
            }
        }
    }
    (patches, listed)
}

/// Every row a walk of `row` at `page_chars` reads: the row, then each
/// branch it offers, followed (as copied, unchanged) until none is left.
async fn walk(server: &MockServer, row: Value, page_chars: Option<usize>) -> Vec<Value> {
    let mut pending = vec![row];
    let mut rows = Vec::new();
    while let Some(query) = pending.pop() {
        assert!(rows.len() < 200, "the walk ends");
        let data = read_with_budget(server, query, page_chars).await;
        assert_history_page_contract(&data);
        // The row's one walk continues every asked section; a branch
        // (`next.files`, `next.patches`) only what the read did not ask for.
        for walk in ["nextPage", "files", "patches"] {
            if let Some(next) = data.pointer(&format!("/next/{walk}/input")) {
                let saved = octocode_runtime_base::contracts::validate_saved(
                    "ghGetHistoryItem",
                    next.clone(),
                )
                .expect("an executable walk");
                let rows = saved["queries"].as_array().expect("rows");
                pending.extend(rows.iter().rev().cloned());
            }
        }
        rows.push(data);
    }
    rows
}

#[tokio::test]
async fn a_small_page_row_and_its_branches_rebuild_the_default_row_once() {
    let server = MockServer::builder().start().await;
    let files = (0..8)
        .map(|at| {
            let body = (1..=8)
                .map(|line| format!("+    let value_{line} = compute(input_{line}, &config_{at});"))
                .collect::<Vec<_>>()
                .join("\n");
            json!({"filename": format!("src/module_{at}.rs"), "status": "modified",
                "additions": 8, "deletions": 0, "patch": format!("@@ -0,0 +1,8 @@\n{body}")})
        })
        .collect::<Vec<_>>();
    let mut raw = commit_raw(HEAD, "spread a change over modules");
    raw["files"] = Value::Array(files);
    mount_json(
        &server,
        format!("/api/v3/repos/o/r/commits/{HEAD}"),
        200,
        raw,
    )
    .await;
    let query = json!({"operation":"commit","owner":"o","repo":"r","ref":HEAD,
        "sections":["files","patches"]});
    let default = walk(&server, query.clone(), None).await;
    assert_eq!(default.len(), 1, "the default page holds the row whole");
    let (expected, files) = joined(&default);
    assert_eq!(files.len(), 8, "{}", default[0]);
    let mut files = files;
    files.sort();
    for small in [3, 6, 12].map(|part| default_page_chars() / part) {
        let rows = walk(&server, query.clone(), Some(small)).await;
        assert!(rows.len() > 1, "a {small}-char page cuts the row");
        let (patches, listed) = joined(&rows);
        assert_eq!(patches, expected, "{small}: every patch, once, in order");
        let mut sorted = listed.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            listed.len(),
            "{small}: no file listed twice: {listed:?}"
        );
        assert_eq!(sorted, files, "{small}: every file listed");
    }
}

fn default_page_chars() -> usize {
    octocode_runtime_base::execution::RuntimeLimits::DEFAULT.auto_page_chars
}
