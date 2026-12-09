//! Built-in tool validation, paging, path confinement, and notification tests.

use serde_json::{Value, json};

use crate::mcp::Session;
use crate::rpc::INVALID_PARAMS;
use crate::search::DEFAULT_PAGE;
use crate::window::count_occurrences;

use super::{FakeWindow, UNUSED_DISMISSED, call_tool, result_texts};

#[test]
fn tool_schema_checks_types_required_fields_and_unknown_keys() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[("a.rs", "hi\n", false)]);

    let unknown = call_tool(&mut session, &mut win, json!({ "name": "bogus" }));
    assert_eq!(unknown["error"]["code"], INVALID_PARAMS);
    assert!(
        unknown["error"]["message"]
            .as_str()
            .unwrap()
            .contains("read")
    );

    let missing = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "read", "arguments": {} }),
    );
    assert_eq!(missing["error"]["code"], INVALID_PARAMS);
    assert!(
        missing["error"]["message"]
            .as_str()
            .unwrap()
            .contains("`path`")
    );

    let extra = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "read", "arguments": { "path": "a.rs", "wat": 1 } }),
    );
    assert_eq!(extra["error"]["code"], INVALID_PARAMS);
    assert!(
        extra["error"]["message"]
            .as_str()
            .unwrap()
            .contains("`wat`")
    );

    let zero = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "read", "arguments": { "path": "a.rs", "line": 0 } }),
    );
    assert_eq!(zero["error"]["code"], INVALID_PARAMS);
}

#[test]
fn read_pages_by_line_and_reports_unsaved_buffer() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[("src/lib.rs", "one\ntwo\nthree\nfour\n", true)]);

    let page1 = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "read", "arguments": { "path": "src/lib.rs", "line": 1, "limit": 2 } }),
    );
    assert_eq!(page1["result"]["isError"], false);
    let texts = result_texts(&page1);
    let head: Value = serde_json::from_str(&texts[0]).unwrap();
    assert_eq!(head["unsaved"], true);
    assert_eq!(head["totalLines"], 4);
    assert_eq!(head["nextLine"], 3);
    assert_eq!(texts[1], "one\ntwo\n");

    let page2 = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "read", "arguments": { "path": "src/lib.rs", "line": 3, "limit": 5 } }),
    );
    let texts2 = result_texts(&page2);
    let head2: Value = serde_json::from_str(&texts2[0]).unwrap();
    assert!(head2.get("nextLine").is_none());
    assert_eq!(texts2[1], "three\nfour\n");
}

#[test]
fn search_pages_cached_hits_and_surfaces_incomplete_scope() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[
        ("a.rs", "needle one\nplain\nneedle two\n", false),
        ("b.rs", "needle three\nneedle four\nneedle five\n", false),
    ]);
    win.stop_after = Some(4);
    win.unsaved_skipped = vec!["dirty.rs".to_owned()];

    let p1 = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "search", "arguments": { "text": "needle", "limit": 2 } }),
    );
    let body1: Value = serde_json::from_str(&result_texts(&p1)[0]).unwrap();
    assert_eq!(body1["matches"].as_array().unwrap().len(), 2);
    assert_eq!(body1["total"], 4);
    assert_eq!(body1["nextOffset"], 2);
    assert_eq!(body1["unreadBeyond"], true);
    assert_eq!(body1["unsavedNotSearched"], json!(["dirty.rs"]));
    assert_eq!(win.search_runs, 1);

    // Paging with offset > 0 and the same query reuses the kept result even if files change.
    call_tool(
        &mut session,
        &mut win,
        json!({ "name": "write", "arguments": { "path": "c.rs", "content": "needle six\n" } }),
    );
    let p2 = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "search", "arguments": { "text": "needle", "offset": 2, "limit": 2 } }),
    );
    let body2: Value = serde_json::from_str(&result_texts(&p2)[0]).unwrap();
    assert_eq!(body2["matches"].as_array().unwrap().len(), 2);
    assert!(body2.get("nextOffset").is_none());
    assert_eq!(
        win.search_runs, 1,
        "page two must come from the kept result"
    );

    // Offset 0 runs a fresh search.
    call_tool(
        &mut session,
        &mut win,
        json!({ "name": "search", "arguments": { "text": "needle" } }),
    );
    assert_eq!(win.search_runs, 2);
}

#[test]
fn search_uses_default_page_when_limit_omitted() {
    let mut session = Session::default();
    let mut body = String::new();
    for i in 0..150 {
        use std::fmt::Write as _;
        let _ = writeln!(body, "hit {i}");
    }
    let mut win = FakeWindow::with_files(&[("big.txt", &body, false)]);
    let reply = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "search", "arguments": { "text": "hit" } }),
    );
    let page: Value = serde_json::from_str(&result_texts(&reply)[0]).unwrap();
    assert_eq!(page["matches"].as_array().unwrap().len(), DEFAULT_PAGE);
    assert_eq!(page["nextOffset"], DEFAULT_PAGE);
}

#[test]
fn edit_write_open_notify_and_overlapping_occurrences_behave() {
    assert_eq!(count_occurrences("aaaa", "aa"), 3);

    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[("main.rs", "fn a() {}\nfn b() {}\n", false)]);

    let escape = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "read", "arguments": { "path": "../secret" } }),
    );
    assert_eq!(escape["result"]["isError"], true);
    assert!(result_texts(&escape)[0].contains("`..`"));

    let git_dir = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "read", "arguments": { "path": ".Git/config" } }),
    );
    assert_eq!(git_dir["result"]["isError"], true);

    let abs = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "write", "arguments": { "path": "/etc/passwd", "content": "x" } }),
    );
    assert_eq!(abs["result"]["isError"], true);

    let ambig = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "edit", "arguments": { "path": "main.rs", "oldText": "fn ", "newText": "pub fn " } }),
    );
    assert_eq!(ambig["result"]["isError"], true);
    assert!(result_texts(&ambig)[0].contains("2 times"));

    let edited = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "edit", "arguments": { "path": "main.rs", "oldText": "fn a()", "newText": "pub fn a()" } }),
    );
    assert_eq!(edited["result"]["isError"], false);
    assert_eq!(win.files["main.rs"].0, "pub fn a() {}\nfn b() {}\n");

    call_tool(
        &mut session,
        &mut win,
        json!({ "name": "open", "arguments": { "path": "main.rs", "line": 2, "diff": true } }),
    );
    assert_eq!(win.opened, vec![("main.rs".to_owned(), Some(2), true)]);

    win.answer_button = None;
    let agent_notify = call_tool(
        &mut session,
        &mut win,
        json!({
            "name": "notify",
            "arguments": { "title": "Ship?", "buttons": [{ "id": "go", "label": "Ship" }] }
        }),
    );
    assert_eq!(agent_notify["error"]["code"], INVALID_PARAMS);

    let dismissed = session
        .answer(
            &json!({
                "jsonrpc": "2.0",
                "id": 99,
                "method": crate::mcp::SYSTEM_NOTIFY_METHOD,
                "params": { "title": "Ship?", "buttons": [{ "id": "go", "label": "Ship" }] }
            })
            .to_string(),
            &mut win,
        )
        .unwrap();
    let body: Value = serde_json::from_str(&result_texts(&dismissed)[0]).unwrap();
    assert_eq!(body["button"], UNUSED_DISMISSED);

    let reserved = session
        .answer(
            &json!({
                "jsonrpc": "2.0",
                "id": 100,
                "method": crate::mcp::SYSTEM_NOTIFY_METHOD,
                "params": { "title": "Bad", "buttons": [{ "id": "dismissed", "label": "No" }] }
            })
            .to_string(),
            &mut win,
        )
        .unwrap();
    assert_eq!(reserved["result"]["isError"], true);
}

#[test]
fn revision_cas_dirty_tab_guard_and_lsp_diagnostics_schemas_behave() {
    let mut session = Session::default();
    let mut dirty_win = FakeWindow::with_files(&[("dirty.rs", "let x = 1;\n", true)]);
    let read_dirty = call_tool(
        &mut session,
        &mut dirty_win,
        json!({ "name": "read", "arguments": { "path": "dirty.rs" } }),
    );
    let dirty_head: Value = serde_json::from_str(&result_texts(&read_dirty)[0]).unwrap();
    let rev = dirty_head["revision"].as_str().unwrap().to_owned();

    let clobber = call_tool(
        &mut session,
        &mut dirty_win,
        json!({ "name": "write", "arguments": { "path": "dirty.rs", "content": "clobbered\n" } }),
    );
    assert_eq!(clobber["result"]["isError"], true);
    assert_eq!(dirty_win.files["dirty.rs"].0, "let x = 1;\n");

    let stale = call_tool(
        &mut session,
        &mut dirty_win,
        json!({
            "name": "edit",
            "arguments": {
                "path": "dirty.rs",
                "oldText": "let x = 1;",
                "newText": "let x = 2;",
                "expectedRevision": "0:0000000000000000"
            }
        }),
    );
    assert_eq!(stale["result"]["isError"], true);

    let cas_ok = call_tool(
        &mut session,
        &mut dirty_win,
        json!({
            "name": "write",
            "arguments": {
                "path": "dirty.rs",
                "content": "let x = 2;\n",
                "expectedRevision": rev
            }
        }),
    );
    assert_eq!(cas_ok["result"]["isError"], false);

    let diag = call_tool(
        &mut session,
        &mut dirty_win,
        json!({ "name": "lsp", "arguments": { "action": "diagnostics", "severity": "error" } }),
    );
    assert_eq!(diag["result"]["isError"], false);

    let bad_sev = call_tool(
        &mut session,
        &mut dirty_win,
        json!({ "name": "lsp", "arguments": { "action": "diagnostics", "severity": "fatal" } }),
    );
    assert_eq!(bad_sev["error"]["code"], INVALID_PARAMS);

    let lsp_missing_pos = call_tool(
        &mut session,
        &mut dirty_win,
        json!({ "name": "lsp", "arguments": { "action": "hover", "path": "dirty.rs" } }),
    );
    assert_eq!(lsp_missing_pos["result"]["isError"], true);

    let lsp_sym = call_tool(
        &mut session,
        &mut dirty_win,
        json!({ "name": "lsp", "arguments": { "action": "symbols", "query": "main" } }),
    );
    assert_eq!(lsp_sym["result"]["isError"], false);
}

#[test]
fn search_carries_overflow_disclosure_to_final_page_for_5000_vs_5001_hits() {
    let mut session = Session::default();
    let body_5000 = "hit\n".repeat(5_000);
    let mut win_exact = FakeWindow::with_files(&[("exact.txt", &body_5000, false)]);
    win_exact.stop_after = Some(5_000);

    let last_exact = call_tool(
        &mut session,
        &mut win_exact,
        json!({ "name": "search", "arguments": { "text": "hit", "offset": 4_900, "limit": 100 } }),
    );
    let exact_val: Value = serde_json::from_str(&result_texts(&last_exact)[0]).unwrap();
    assert_eq!(exact_val["total"], 5_000);
    assert_eq!(exact_val["matches"].as_array().unwrap().len(), 100);
    assert!(exact_val.get("nextOffset").is_none());
    assert_eq!(exact_val["unreadBeyond"], false);
    assert!(exact_val.get("unread").is_none());

    let body_5001 = "hit\n".repeat(5_001);
    let mut win_over = FakeWindow::with_files(&[("over.txt", &body_5001, false)]);
    win_over.stop_after = Some(5_000);

    let first_over = call_tool(
        &mut session,
        &mut win_over,
        json!({ "name": "search", "arguments": { "text": "hit", "limit": 100 } }),
    );
    let first_val: Value = serde_json::from_str(&result_texts(&first_over)[0]).unwrap();
    assert_eq!(first_val["total"], 5_000);
    assert_eq!(first_val["nextOffset"], 100);
    assert_eq!(first_val["unreadBeyond"], true);

    let last_over = call_tool(
        &mut session,
        &mut win_over,
        json!({ "name": "search", "arguments": { "text": "hit", "offset": 4_900, "limit": 100 } }),
    );
    let last_val: Value = serde_json::from_str(&result_texts(&last_over)[0]).unwrap();
    assert_eq!(last_val["total"], 5_000);
    assert_eq!(last_val["matches"].as_array().unwrap().len(), 100);
    assert!(last_val.get("nextOffset").is_none());
    assert_eq!(last_val["unreadBeyond"], true);
    assert!(last_val["unread"].as_str().unwrap().contains("5000"));
}
