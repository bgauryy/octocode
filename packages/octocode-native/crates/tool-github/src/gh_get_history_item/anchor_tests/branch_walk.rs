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

/// Follow the actual saved calls across repeated cuts of one renamed file.
/// The expected stream is constructed independently from the fixture's lines.
#[tokio::test]
async fn repeated_patch_continuations_reconstruct_renamed_file_at_snapshot() {
    let server = MockServer::builder().start().await;
    let mut patch = String::from("@@ -10,40 +10,40 @@\n");
    let mut expected = patch.clone();
    for line in 10..50 {
        let removed = format!("-old {line} café\n");
        let added = format!("+new {line} 界\n");
        patch.push_str(&removed);
        patch.push_str(&added);
        expected.push_str(&format!("{line} {removed}{line} {added}"));
    }
    let mut raw = commit_raw(HEAD, "rename and edit");
    raw["files"] = json!([{"filename":"src/new.rs","previous_filename":"src/old.rs",
        "status":"renamed","additions":40,"deletions":40,"patch":patch}]);
    mount_json(
        &server,
        format!("/api/v3/repos/o/r/commits/{HEAD}"),
        200,
        raw,
    )
    .await;
    let mut query = json!({"operation":"commit","owner":"o","repo":"r","ref":HEAD,
        "sections":["patches"]});
    let mut joined = String::new();
    let mut pages = 0;
    let mut offset = 0;
    loop {
        assert!(pages < 100, "continuation must terminate");
        let out = read_with_budget(&server, query, Some(300)).await;
        assert_eq!(out["commitSha"], HEAD, "{out}");
        assert!(
            out.get("isPartial").is_none(),
            "local paging is not upstream truncation: {out}"
        );
        let files = out["files"].as_array().expect("files");
        assert_eq!(files.len(), 1, "{out}");
        let file = &files[0];
        assert_eq!(file["path"], "src/new.rs", "{out}");
        if pages == 0 {
            assert_eq!(file["previousPath"], "src/old.rs", "{out}");
        }
        let fragment = file["patch"].as_str().expect("patch fragment");
        assert_eq!(
            out["sectionPagination"]["patches"]["offset"], offset,
            "{out}"
        );
        joined.push_str(fragment);
        offset += fragment.chars().count();
        pages += 1;
        let Some(next) = out.pointer("/next/nextPage/input") else {
            break;
        };
        let saved =
            octocode_runtime_base::contracts::validate_saved("ghGetHistoryItem", next.clone())
                .expect("executable continuation");
        query = saved["queries"][0].clone();
        assert_eq!(query["ref"], HEAD);
        assert_eq!(query["offset"], offset);
    }
    assert!(pages > 2, "requires repeated recovery");
    assert_eq!(
        joined, expected,
        "no missing or duplicated characters or coordinates"
    );
}

#[tokio::test]
async fn truncated_provider_patch_is_not_reported_as_complete() {
    let server = MockServer::builder().start().await;
    let mut raw = commit_raw(HEAD, "partial provider patch");
    raw["parents"] = json!([{"sha":BASE}]);
    raw["files"] = json!([{"filename":"src/a.rs","status":"modified","additions":3,
        "deletions":3,"sha":"4444444444444444444444444444444444444444",
        "patch":"@@ -1,3 +1,3 @@\n-old one\n+new one\n"}]);
    mount_json(
        &server,
        format!("/api/v3/repos/o/r/commits/{HEAD}"),
        200,
        raw,
    )
    .await;
    let out = read(
        &server,
        json!({"operation":"commit","owner":"o","repo":"r",
        "ref":HEAD,"sections":["patches"]}),
    )
    .await;
    assert_eq!(
        out["isPartial"], true,
        "truncated upstream hunk must be disclosed: {out}"
    );
    for (name, reference) in [("readAtCommit", HEAD), ("readParent", BASE)] {
        let query = &out["next"][name]["input"]["queries"][0];
        assert_eq!(query["path"], "src/a.rs", "{out}");
        assert_eq!(query["ref"], reference, "{out}");
    }
    let filtered = read(
        &server,
        json!({"operation":"commit","owner":"o","repo":"r",
        "ref":HEAD,"sections":["patches"],"matchString":["absent-term"]}),
    )
    .await;
    assert_eq!(filtered["isPartial"], true, "{filtered}");
    assert_eq!(
        filtered["unsearchedFiles"][0], "!truncated src/a.rs",
        "{filtered}"
    );
    let search = &filtered["next"]["searchUnpatchedFile"]["input"]["queries"][0];
    assert_eq!(search["path"], "src/a.rs", "{filtered}");
    assert_eq!(search["ref"], HEAD, "{filtered}");
    let matched = read(
        &server,
        json!({"operation":"commit","owner":"o","repo":"r",
        "ref":HEAD,"sections":["patches"],"matchString":["old one"]}),
    )
    .await;
    assert_eq!(matched["isPartial"], true, "{matched}");
    assert_eq!(
        matched["files"][0]["patchUnavailable"], "truncated",
        "{matched}"
    );
}

#[tokio::test]
async fn gap_first_seen_on_a_later_window_leads_to_source_once() {
    let server = MockServer::builder().start().await;
    let mut raw = commit_raw(HEAD, "gap on later window");
    raw["parents"] = json!([{"sha": BASE}]);
    let patch = format!(
        "@@ -0,0 +1,50 @@\n{}",
        "+long enough for several windows\n".repeat(50)
    );
    raw["files"] = json!([
        {"filename":"src/whole.rs","status":"modified","sha":HEAD,"changes":50,"patch":patch},
        {"filename":"src/partial.rs","status":"modified","sha":BASE,"changes":51,"patch":patch}
    ]);
    mount_json(
        &server,
        format!("/api/v3/repos/o/r/commits/{HEAD}"),
        200,
        raw,
    )
    .await;
    let mut query =
        json!({"owner":"o","repo":"r","operation":"commit","ref":HEAD,"sections":["patches"]});
    let mut recoveries = 0;
    for page in 0..100 {
        let out = read_with_budget(&server, query, Some(300)).await;
        let gap = out["files"]
            .as_array()
            .expect("files")
            .iter()
            .any(|f| f["patchUnavailable"] == "truncated");
        for (key, reference) in [("readAtCommit", HEAD), ("readParent", BASE)] {
            let read = &out["next"][key]["input"]["queries"][0];
            assert_eq!(!read.is_null(), gap, "{out}");
            if gap {
                assert!(page > 0);
                assert_eq!(read["path"], "src/partial.rs");
                assert_eq!(read["ref"], reference);
            }
        }
        recoveries += usize::from(gap);
        let Some(next) = out.pointer("/next/nextPage/input") else {
            assert_eq!(recoveries, 1);
            return;
        };
        let saved =
            octocode_runtime_base::contracts::validate_saved("ghGetHistoryItem", next.clone())
                .expect("valid next page");
        query = saved["queries"][0].clone();
    }
    panic!("continuation failed to terminate");
}
