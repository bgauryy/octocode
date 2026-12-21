//! S4a: a hit in a line past `LONG_LINE_BYTES` is a window of that line: the row
//! states its column, and its value is the line's own text there. It offers
//! the complete line as a separate read.
use super::*;
use octocode_security::LONG_LINE_BYTES;
use octocode_test_support::json_fixture;

#[test]
fn a_hit_in_a_line_past_a_whole_read_is_a_window_with_its_column() {
    let root = tempfile::tempdir().expect("fixture");
    fs::create_dir_all(root.path().join("src")).expect("dir");
    let before = "z".repeat(LONG_LINE_BYTES / 2);
    let line = format!("{before} NEEDLE {}", "z".repeat(LONG_LINE_BYTES / 2 + 2));
    fs::write(root.path().join("src/one.txt"), &line).expect("fixture");
    let (policy, security) = policy_for(root.path());
    let request = ls_query(
        json_fixture(r#"{"path": "src", "matchString": ["NEEDLE"]}"#),
        None,
    );
    let row = search_in(&request, &policy, &security, None)
        .expect("search")
        .to_row()
        .expect("row");
    let hit = &row["files"][0]["matches"][0];
    let value = hit["value"].as_str().expect("a value");
    assert!(
        value.len() < line.len(),
        "a window of the line: {}",
        value.len()
    );
    let start = line.find(value).expect("the value is the line's own text");
    assert!(start > 0, "the window starts inside the line");
    assert_eq!(
        hit["column"].as_u64(),
        Some(before.len() as u64 + 2),
        "the hit's 1-based column"
    );
    assert!(row.get("hints").is_none(), "{row}");
    assert_eq!(related_calls(&row).len(), 1, "{row}");
}

/// Clipped lines get targeted reads even after response guidance filtering.
/// Multiple windows and multiple lines in one file share one file query.
#[test]
fn window_rows_offer_one_read_per_file_with_one_range_per_clipped_line() {
    let root = tempfile::tempdir().expect("fixture");
    fs::create_dir_all(root.path().join("src")).expect("dir");
    let filler = "z".repeat(octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE);
    let line = format!("{filler} NEEDLE {filler} NEEDLE {filler}");
    fs::write(
        root.path().join("src/one.txt"),
        format!("ordinary NEEDLE\n{line}\nseparator\n{line}\n"),
    )
    .expect("fixture");
    fs::write(root.path().join("src/two.txt"), &line).expect("fixture");
    // A file with only complete hits belongs in the answer, never the read.
    fs::write(root.path().join("src/whole.txt"), "ordinary NEEDLE").expect("fixture");
    fs::write(root.path().join("outside.txt"), &line).expect("fixture");
    let (policy, security) = policy_for(root.path());
    let request = ls_query(
        json_fixture(r#"{"path": "src", "matchString": ["NEEDLE"]}"#),
        None,
    );
    let row = search_in(&request, &policy, &security, None)
        .expect("search")
        .to_row()
        .expect("row");
    assert!(
        row["files"]
            .as_array()
            .expect("files")
            .iter()
            .any(|file| file["path"] == "src/whole.txt"),
        "{row}"
    );
    let hits = row["files"][0]["matches"].as_array().expect("hits");
    assert!(hits[0].get("column").is_none(), "{row}");
    assert!(
        hits.iter()
            .filter(|hit| hit["line"] == 2 && hit["column"].is_number())
            .count()
            > 1,
        "the fixture must give multiple windows on one line: {row}"
    );
    let mut output = serde_json::json!({"results": [{"index": 0, "data": row}]});
    octocode_runtime_base::response::workflow_lead::retain_guidance(
        octocode_runtime_base::id::ToolId::LocalSearch,
        &mut output,
        &serde_json::json!({"queries": [request]}),
    );
    let data = &output["results"][0]["data"];
    assert_eq!(
        data["related"].as_array().map(Vec::len),
        Some(1),
        "the file queries share one related call: {data}"
    );
    let read = &data["related"][0];
    assert_eq!(read["tool"], "localFetch", "{read}");
    assert_eq!(
        read["input"]["queries"],
        serde_json::json!([
            {"path":"src/one.txt","view":"content","ranges":[{"startLine":2,"endLine":2},{"startLine":4,"endLine":4}]},
            {"path":"src/two.txt","view":"content","ranges":[{"startLine":1,"endLine":1}]},
        ]),
        "{read}"
    );
}

/// A windowed hit is stated once: its row names the file and its column
/// marks the window. No warning restates the path or the rule the tool
/// description already states, whether the query's path is absolute or a
/// nested relative one.
#[test]
fn a_windowed_hit_names_its_path_once_on_its_row() {
    let root = tempfile::tempdir().expect("fixture");
    fs::create_dir_all(root.path().join("pkg/sub")).expect("dir");
    let line = format!(
        "{} NEEDLE {}",
        "z".repeat(LONG_LINE_BYTES / 2),
        "z".repeat(LONG_LINE_BYTES / 2 + 2)
    );
    fs::write(root.path().join("pkg/sub/long.txt"), &line).expect("fixture");
    let (policy, security) = policy_for(root.path());
    for path in [
        root.path().join("pkg").to_string_lossy().into_owned(),
        "pkg".to_owned(),
        "pkg/sub".to_owned(),
    ] {
        let request = ls_query(
            serde_json::json!({"path": path, "matchString": ["NEEDLE"]}),
            None,
        );
        let row = search_in(&request, &policy, &security, None)
            .expect("search")
            .to_row()
            .expect("row");
        let shown = row["files"][0]["path"].as_str().expect("row path");
        assert!(
            row["files"][0]["matches"][0]["column"].as_u64().is_some(),
            "{path}: the column marks the window: {row}"
        );
        let warnings = row["warnings"].to_string();
        assert!(
            !warnings.contains(shown) && !warnings.contains("long.txt"),
            "{path}: a warning restates the path: {row}"
        );
    }
}

/// A hit shown as a part of its long line holds none of the context lines the
/// command asked for: the row says so, and the read it leads to holds them.
#[test]
fn a_windowed_hit_leads_to_the_context_lines_asked_around_it() {
    let long = "x".repeat(9_000);
    let text = format!("one\ntwo\n{long} needle {long}\nfour\nfive\n");
    let files = [("a.js", text.as_str())];
    let search = |context: serde_json::Value| {
        search_fixture(
            &files,
            ls_query(
                serde_json::json!({"matchString": ["needle"], "contextLines": context}),
                None,
            ),
        )
    };
    let reads = |row: &serde_json::Value| {
        octocode_runtime_base::test_support::checks::leads(row)
            .into_iter()
            .find(|call| call.tool == "localFetch")
            .map(|call| call.query["queries"][0]["ranges"][0].clone())
            .expect("the line's read")
    };
    let around = search(serde_json::json!({"before": 2, "after": 1}));
    assert_eq!(
        reads(&around),
        serde_json::json!({"startLine": 1, "endLine": 4}),
        "{around}"
    );
    assert!(
        around["warnings"].to_string().contains("context lines"),
        "{around}"
    );
    let alone = search(serde_json::json!({"before": 0, "after": 0}));
    assert_eq!(
        reads(&alone),
        serde_json::json!({"startLine": 3, "endLine": 3}),
        "{alone}"
    );
    assert!(
        !alone["warnings"].to_string().contains("context lines"),
        "{alone}"
    );
}

/// A hit further into its line than a page of the line's read reaches leads
/// first to the search that shows the text around it, which answers in one
/// page; a hit a first page holds keeps the read alone.
#[test]
fn a_hit_deep_in_its_line_leads_to_the_text_around_it() {
    let page = octocode_runtime_base::response::page_windows::page_chars(None, 0);
    let item = |index: usize| format!("\"item{index:06}\",");
    let items = |from: usize, to: usize| (from..to).map(item).collect::<String>();
    let near = format!("{}NEEDLE(1),{}", items(0, 20), items(20, page));
    let deep = format!("{}NEEDLE(2),{}", items(0, page), items(page, 2 * page));
    let root = tempfile::tempdir().expect("fixture");
    fs::write(root.path().join("near.js"), &near).expect("fixture");
    fs::write(root.path().join("deep.js"), &deep).expect("fixture");
    let (policy, security) = policy_for(root.path());
    for (fields, deepest) in [
        (serde_json::json!({"matchString": ["NEEDLE("]}), "NEEDLE(2)"),
        (
            serde_json::json!({"matchString": ["NEEDLE\\(\\d|absent"], "regexEngine": "rust"}),
            "NEEDLE(2)",
        ),
        (
            serde_json::json!({"matchString": ["needle"], "caseMode": "insensitive", "wholeWord": true}),
            "NEEDLE(2)",
        ),
    ] {
        let mut query = fields.clone();
        query["path"] = serde_json::json!(root.path());
        let found = search_in(&ls_query(query, None), &policy, &security, None).expect("search");
        let shown = found
            .files
            .iter()
            .filter(|file| file.path.ends_with("deep.js"))
            .flat_map(|file| file.matches.iter().flatten())
            .map(|hit| hit.value.len())
            .max()
            .expect("a hit");
        let calls = related_calls(&found.to_row().expect("row"));
        let around = calls
            .iter()
            .filter(|call| call.tool == "localSearch")
            .collect::<Vec<_>>();
        assert_eq!(around.len(), 1, "{fields}: {calls:?}");
        let queries = around[0].query["queries"].as_array().expect("queries");
        assert_eq!(queries.len(), 1, "only the deep hit's file: {queries:?}");
        let query: LocalSearchQuery = serde_json::from_value(queries[0].clone()).expect("a query");
        let around = search_in(&query, &policy, &security, None).expect("search");
        assert!(
            around
                .files
                .iter()
                .all(|file| file.path.ends_with("deep.js"))
        );
        let text = &around.files[0].matches.as_ref().expect("hits")[0].value;
        assert!(text.contains(deepest), "{fields}: {text}");
        assert!(text.len() > shown, "{fields}: {} <= {shown}", text.len());
        assert!(deep.contains(text.as_str()), "{fields}: {text}");
        assert!(
            calls.iter().any(|call| call.tool == "localFetch"),
            "{fields}: {calls:?}"
        );
    }
}
