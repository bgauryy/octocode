//! Read windows: heads, ranges, minified walks and the response window sizing a page.
use super::*;
use octocode_test_support::json_fixture;

/// A window is exactly what was asked: a `ranges` or `matchString`
/// read of a small file returns those lines, never the whole file, in
/// the default view and verbatim alike. A `ranges` read can always ask
/// for more.
#[tokio::test]
async fn windows_stay_windows_on_small_files() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let small: String = (1..=30).map(|i| format!("line {i}\n")).collect();
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/small.py".to_owned(),
        200,
        serde_json::json!({"type":"file","encoding":"base64","content":STANDARD.encode(&small)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let base = || serde_json::json!({"owner":"a","repo":"b","path":"small.py","ref":sha});
    let mut matched = base();
    matched["matchString"] = json_fixture(r#"["line 12"]"#);
    matched["contextLines"] = json_fixture(r#"{"before": 1, "after": 1}"#);
    let window = read(&provider, matched).await;
    let file = &window.file.content;
    assert_eq!(file.matched_lines, vec![12]);
    assert_eq!(
        file.source_line_ranges,
        vec![octocode_tools_shared::source_view::LineRange { start: 11, end: 13 }]
    );
    for minify in [None, Some("compact")] {
        let mut ranged = base();
        ranged["ranges"] = json_fixture(r#"[{"startLine": 1, "endLine": 15}]"#);
        if let Some(mode) = minify {
            ranged["view"] = mode.into();
        }
        let window = read(&provider, ranged).await;
        let content = window.file.content.content.clone().unwrap_or_default();
        assert!(content.contains("line 15"), "{content}");
        assert!(!content.contains("line 16"), "{minify:?}: {content}");
    }
}

/// The content view is line faithful: a `ranges` read of comment lines
/// comes back verbatim, and a whole-file read keeps every line. The compact
/// view (the one the default minify setting states on a row that leaves
/// `view` out) drops comments and spare whitespace, and each kept line keeps
/// its source line number.
#[tokio::test]
async fn the_content_view_is_line_faithful_and_the_compact_view_keeps_source_lines() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let body = "/*!\n * express\n * MIT Licensed\n */\n\n'use strict';\n\n// a note\nvar a = 1;\n";
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/lib%2Fr.js",
        200,
        serde_json::json!({"type":"file","encoding":"base64","content":STANDARD.encode(body)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let ranged = read(
        &provider,
        serde_json::json!({"owner":"a","repo":"b","path":"lib/r.js","ref":sha,"view":"content","ranges":[{"startLine": 1, "endLine": 3}]}),
    )
    .await;
    let file = &ranged.file.content;
    assert_eq!(file.status, ReadStatus::Success, "{file:?}");
    assert_eq!(
        file.content.as_deref(),
        Some("/*!\n * express\n * MIT Licensed\n"),
        "{file:?}"
    );
    let whole = read(
        &provider,
        serde_json::json!({"owner":"a","repo":"b","path":"lib/r.js","ref":sha,"view":"content"}),
    )
    .await;
    let file = &whole.file.content;
    assert_eq!(file.content.as_deref(), Some(body), "{file:?}");
    assert_eq!(file.returned_lines, Some(9), "{file:?}");
    let compact = read(
        &provider,
        serde_json::json!({"owner":"a","repo":"b","path":"lib/r.js","ref":sha,"view":"compact"}),
    )
    .await;
    let file = &compact.file.content;
    assert_eq!(
        file.view,
        Some(octocode_contract_types::ReadView::Compact),
        "{file:?}"
    );
    let kept: Vec<(u64, &str)> = file
        .content
        .as_deref()
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (number, end, text) = octocode_runtime_base::response::numbered::span_row(line)?;
            end.is_none().then_some((number, text))
        })
        .collect();
    let source: Vec<&str> = body.lines().collect();
    assert!(!kept.is_empty(), "{file:?}");
    for (number, text) in kept {
        let at = usize::try_from(number).expect("source line number");
        // Compaction drops whitespace, never a token.
        let tokens = |line: &str| line.split_whitespace().collect::<String>();
        assert_eq!(tokens(source[at - 1]), tokens(text), "{file:?}");
    }
}

/// `ranges` that all start past the file end fail with a runnable
/// repair: the same read of the file's last window, as wide as the
/// widest requested range, at the read commit.
#[tokio::test]
async fn ranges_past_the_end_repair_to_the_last_window() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let small: String = (1..=30).map(|i| format!("line {i}\n")).collect();
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/small.py".to_owned(),
        200,
        serde_json::json!({"type":"file","encoding":"base64","content":STANDARD.encode(&small)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let past = read(
        &provider,
        serde_json::json!({"owner":"a","repo":"b","path":"small.py","ref":sha,"ranges":[{"startLine": 99, "endLine": 103}, {"startLine": 200, "endLine": 201}]}),
    )
    .await;
    let file = &past.file;
    assert!(file.content.error.is_some(), "{:?}", file.content);
    let repair = &file.calls.as_ref().expect("repair lead")["repair"];
    assert_eq!(repair["tool"], "ghGetFileContent", "{repair}");
    let row = &repair["input"]["queries"][0];
    assert_eq!(
        row["ranges"],
        json_fixture(r#"[{"startLine": 26, "endLine": 30}]"#),
        "{repair}"
    );
    assert_eq!(row["ref"], sha, "{repair}");
    assert_eq!(row["path"], "small.py", "{repair}");
    // A range that reaches into the file is read (clamped), not repaired.
    let inside = read(
        &provider,
        serde_json::json!({"owner":"a","repo":"b","path":"small.py","ref":sha,"ranges":[{"startLine": 29, "endLine": 40}]}),
    )
    .await;
    assert!(inside.file.content.error.is_none());
    assert!(
        inside
            .file
            .calls
            .as_ref()
            .is_none_or(|next| next.get("repair").is_none()),
        "{:?}",
        inside.file.calls
    );
}

/// A path-only read of a file over one page gets localFetch's guarded
/// head, not a 2,000-line page; the continuation reaches the rest, and
/// an explicit whole-file read stays one call away.
#[tokio::test]
async fn default_read_uses_budget_and_canonical_cursor_progress() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let body = "ordinary source line\n".repeat(20_000);
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/big.txt",
        200,
        json!({"type":"file","encoding":"base64","content":STANDARD.encode(&body)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let result = read(
        &provider,
        json!({"owner":"a","repo":"b","path":"big.txt","ref":sha}),
    )
    .await;
    let next = result.file.calls.expect("budget requires continuation");
    let row = &next["nextPage"]["input"]["queries"][0];
    assert_eq!(row["ref"], sha);
    assert!(
        row["readProgress"]["offset"]
            .as_u64()
            .is_some_and(|offset| offset > 0)
    );
    assert!(row.get("offset").is_none());
    assert!(row.get("fullContent").is_none());
}

#[tokio::test]
async fn a_minified_file_walks_to_its_end_through_next_continue() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let body: String = (0..40_000)
        .map(|i| format!("needle{i} "))
        .collect::<String>()
        .chars()
        .take(300_000)
        .collect();
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/min.js",
        200,
        serde_json::json!({"type":"file","encoding":"base64","content":STANDARD.encode(&body)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let mut query = serde_json::json!({"owner":"a","repo":"b","path":"min.js","ref":sha});
    let (mut text, mut pages) = (String::new(), 0);
    loop {
        let result = read(&provider, query).await;
        let file = &result.file;
        assert_eq!(file.content.error_code, None, "{:?}", file.content);
        assert!(!file.content.out_of_range, "{:?}", file.content);
        text.push_str(file.content.content.as_deref().unwrap_or_default());
        pages += 1;
        assert!(pages < 40, "runaway paging");
        match file.calls.as_ref().map(|next| next["nextPage"].clone()) {
            Some(next) if !next.is_null() => {
                query = next["input"]["queries"][0].clone();
            }
            _ => break,
        }
    }
    // Byte pages follow the response window `read` serves in: none is over
    // its room, and none is far under it.
    let room = octocode_tools_shared::source_view::pagination::line_page_bytes(Some(50_000));
    assert!(
        (body.len().div_ceil(room)..=body.len().div_ceil(room / 2)).contains(&pages),
        "{pages} pages of a {room}-character room"
    );
    assert!(text == body, "pages join into the file exactly once");
}

#[tokio::test]
async fn oversized_full_content_pages_inline_not_empty() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    mount_json(&server, "/api/v3/repos/a/b/contents/big.txt", 200, serde_json::json!({"type":"file","encoding":"base64","content":STANDARD.encode("line of text\n".repeat(6000))})).await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let query: GhGetFileContentQuery = serde_json::from_value(serde_json::json!({
        "owner": "a", "repo": "b", "path": "big.txt", "ref": sha}))
    .expect("query");
    let result = execute_default_regex(
        &provider,
        &query,
        &fixture_context(Duration::from_secs(2), 1 << 20),
        Some(50_000),
    )
    .await
    .expect("result");
    let file = &result.file;
    // The first bounded page comes back inline, not an empty body.
    assert_eq!(file.content.error_code, None);
    assert_eq!(file.content.status, ReadStatus::Success);
    assert!(
        file.content
            .content
            .as_deref()
            .is_some_and(|text| !text.is_empty())
    );
    // More pages show as next.nextPage, not as isPartial (core output
    // schema: isPartial is for scope pagination does not already state).
    assert_eq!(file.content.is_partial, None);
    // The continuation resumes exactly where the page ends: no line of
    // the file falls between the two.
    let window = &file.calls.as_ref().expect("next")["nextPage"]["input"]["queries"][0];
    // Line pages: the offset is the first unread line.
    let line = "line of text\n".len();
    let offset = window["readProgress"]["offset"].as_u64().expect("offset") as usize;
    assert!(offset > 0 && offset < 6000, "{window}");
    assert_eq!(file.content.returned_bytes, Some(offset * line), "{window}");
    assert_eq!(window["ref"], sha, "{window}");
}

/// The row's response window sizes a ranged read's page: a smaller
/// window serves fewer lines, a larger one more, and each page ends in
/// the tool's own `nextPage` at the read commit, so a small
/// `responseChars` never falls through to text pages of the response.
#[tokio::test]
async fn the_response_window_sizes_the_read_page() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let body: String = (1..=3000)
        .map(|line| format!("let value_{line} = compute({line});\n"))
        .collect();
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/src%2Fbig.rs",
        200,
        json!({"type":"file","encoding":"base64","content":STANDARD.encode(&body)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let query: GhGetFileContentQuery = serde_json::from_value(json!({
        "owner":"a","repo":"b","path":"src/big.rs","ref":sha,"ranges":[{"startLine": 1, "endLine": 3000}]}))
    .expect("query");
    let mut lines = Vec::new();
    for window in [5_000, 20_000, 50_000] {
        let read = execute_default_regex(&provider, &query, &default_context(), Some(window))
            .await
            .expect("read");
        let file = &read.file;
        let chars = file
            .content
            .content
            .as_deref()
            .unwrap_or_default()
            .encode_utf16()
            .count();
        assert!(chars <= window, "window {window}: content of {chars} chars");
        let next = file.calls.as_ref().expect("next");
        let page = &next["nextPage"]["input"]["queries"][0];
        assert_eq!(page["ref"], sha, "{next}");
        lines.push(
            file.content
                .content
                .as_deref()
                .unwrap_or_default()
                .lines()
                .count(),
        );
    }
    assert!(lines[0] < lines[1] && lines[1] < lines[2], "{lines:?}");
}

#[tokio::test]
async fn saved_windows_reacquire_only_the_pinned_commit() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    {
        let server = MockServer::builder().start().await;
        mount_json(
            &server,
            "/api/v3/repos/a/b/commits/main",
            200,
            json!({"sha":sha}),
        )
        .await;
        let body = "immutable source line\n".repeat(20_000);
        octocode_test_support::mock_http::list_in_trees(&server, "a", "b", "source.txt").await;
        Mock::given(method("GET"))
            .and(path("/api/v3/repos/a/b/contents/source.txt"))
            .and(query_param("ref", sha))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"type":"file","encoding":"base64","content":STANDARD.encode(body)}),
            ))
            .expect(3)
            .mount(&server)
            .await;
        let provider = mock_provider(&server, RetryPolicy::default());
        let first = read(
            &provider,
            json_fixture(
                r#"{
                    "owner": "a",
                    "repo": "b",
                    "path": "source.txt",
                    "ref": "main"
                }"#,
            ),
        )
        .await;
        let row =
            first.file.calls.expect("saved window")["nextPage"]["input"]["queries"][0].clone();
        assert_eq!(row["ref"], sha);
        assert!(
            row["readProgress"]["offset"]
                .as_u64()
                .is_some_and(|offset| offset > 0)
        );
        let file_reads = |requests: &[wiremock::Request]| {
            requests
                .iter()
                .filter(|request| request.url.path().ends_with("/contents/source.txt"))
                .count()
        };
        let before = file_reads(&server.received_requests().await.expect("requests"));
        let resumed = read(&provider, row.clone()).await;
        let repeated = read(&provider, row).await;
        assert_eq!(resumed.file.content.content, repeated.file.content.content);
        let requests = server.received_requests().await.expect("requests");
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.url.path().ends_with("/commits/main"))
                .count(),
            1
        );
        assert_eq!(
            file_reads(&requests),
            before + 2,
            "each resumed read reacquires pinned bytes"
        );
        server.verify().await;
    }
}

#[tokio::test]
async fn partial_declaration_reads_offer_only_the_missing_lines_at_the_same_commit() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let body = format!(
        "{}fn choose() -> bool {{\n{}    false }}\n",
        "\n".repeat(408),
        "    // explain the fallback\n".repeat(109)
    );
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/decision.rs",
        200,
        json!({"type":"file","encoding":"base64","content":STANDARD.encode(&body)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let base = json!({"owner":"a","repo":"b","path":"decision.rs","ref":sha,"view":"content","ranges":[{"startLine":409,"endLine":430}]});
    let mut query = base.clone();
    for disjoint in [false, true] {
        if disjoint {
            query["ranges"]
                .as_array_mut()
                .unwrap()
                .push(json!({"startLine":450,"endLine":500}));
        }
        let result = read(&provider, query.clone()).await;
        let file = result.file;
        assert!(!file.content.content.as_deref().unwrap().contains("false"));
        let expected = if disjoint {
            json!([{"startLine":431,"endLine":449},{"startLine":501,"endLine":519}])
        } else {
            json!([{"startLine":431,"endLine":519}])
        };
        let warnings = file.content.warnings.join(" ");
        assert!(
            warnings.contains("409-519")
                && warnings.contains(if disjoint { "431-449" } else { "431-519" }),
            "{warnings}"
        );
        // Saved continued work: its replay names nothing again.
        let calls = file.calls.expect("tail");
        assert_eq!(calls["readSpans"]["kind"], "continue", "{calls}");
        let next = calls["readSpans"]["input"]["queries"][0].clone();
        assert!(next["readProgress"].is_object(), "{next}");
        assert_eq!(next["ranges"], expected);
        assert_eq!(next["ref"], sha);
        assert_eq!(next["view"], "content");
        let tail = read(&provider, next).await.file;
        assert!(tail.content.content.as_deref().unwrap().contains("false"));
        assert!(tail.calls.is_none(), "no loop");
    }
    let mut compact = base.clone();
    compact["view"] = json!("compact");
    let result = read(&provider, compact).await.file;
    assert!(result.content.content.as_deref().unwrap().contains("409"));
    assert!(result.content.warnings.join(" ").contains("431-519"));
    let exact = result.calls.expect("exact")["readSpans"]["input"]["queries"][0].clone();
    assert_eq!(exact["view"], "content");
    assert_eq!(exact["ref"], sha);
    let exact = read(&provider, exact).await.file;
    assert!(exact.content.content.as_deref().unwrap().contains("false"));
    assert!(
        exact
            .content
            .content
            .as_deref()
            .unwrap()
            .contains("// explain")
    );

    // A complete compact selection already answers the request. Repeating
    // the entire block as a required exact read wastes a call.
    let complete = read(
        &provider,
        json!({"owner":"a","repo":"b","path":"decision.rs","ref":sha,
        "view":"compact","ranges":[{"startLine":409,"endLine":519}]}),
    )
    .await
    .file;
    assert!(complete.calls.is_none(), "complete compact selection");
    assert!(
        !complete
            .content
            .warnings
            .iter()
            .any(|w| w.contains("Unread"))
    );

    let mut clipped = base.clone();
    clipped["ranges"][0]["endLine"] = json!(500);
    let query = serde_json::from_value(clipped).unwrap();
    let first = execute_default_regex(&provider, &query, &default_context(), Some(1600))
        .await
        .unwrap()
        .file;
    let calls = first.calls.unwrap();
    let page = calls["nextPage"]["input"]["queries"][0].clone();
    let tail = calls["readSpans"]["input"]["queries"][0].clone();
    assert_eq!(tail["ranges"], json!([{"startLine":501,"endLine":519}]));
    assert_eq!(tail["ref"], sha);
    let rest = read(&provider, page).await.file;
    assert_eq!(rest.content.source_line_ranges.last().unwrap().end, 500);
    let mut block = base;
    block["block"] = json!(true);
    let query = serde_json::from_value(block).unwrap();
    let first = execute_default_regex(&provider, &query, &default_context(), Some(1600))
        .await
        .unwrap()
        .file;
    let end = first.content.source_line_ranges.last().unwrap().end;
    assert!(
        first
            .content
            .warnings
            .join(" ")
            .contains(&format!("{}-519", end + 1)),
        "{:?}",
        first.content.warnings
    );
    let calls = first.calls.unwrap();
    assert!(calls.get("read").is_none() && calls.get("readSpans").is_none());
    let page = calls["nextPage"]["input"]["queries"][0].clone();
    assert_eq!(page["ref"], sha);
    let rest = read(&provider, page).await.file;
    assert_eq!(rest.content.source_line_ranges[0].start, end + 1);
    assert!(rest.content.content.as_deref().unwrap().contains("false"));
}

#[tokio::test]
async fn an_unknown_block_boundary_does_not_claim_a_parsed_tail() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let body = "choose\n    entry\n    fallback\n";
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/decision.unknown",
        200,
        json!({"type":"file","encoding":"base64","content":STANDARD.encode(body)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let first = read(&provider,json!({"owner":"a","repo":"b","path":"decision.unknown","ref":sha,"view":"content","ranges":[{"startLine":1,"endLine":2}],"block":true})).await.file;
    assert!(first.content.blocks.is_empty());
    assert!(!first.content.warnings.is_empty());
    let next = first.calls.unwrap()["read"]["input"]["queries"][0].clone();
    assert_eq!(next["ref"], sha);
    let rest = read(&provider, next).await.file;
    assert!(rest.content.content.unwrap().contains("fallback"));
}

#[tokio::test]
async fn a_later_page_declaration_still_offers_its_unselected_tail() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let body = format!(
        "{}fn choose() -> bool {{\n{}    false }}\n",
        "const _: bool = true;\n".repeat(408),
        "    // explain the fallback\n".repeat(109)
    );
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/later.rs",
        200,
        json!({"type":"file","encoding":"base64","content":STANDARD.encode(&body)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    for view in ["content", "compact"] {
        let query =
            serde_json::from_value(json!({"owner":"a","repo":"b","path":"later.rs","ref":sha,
            "view":view,"ranges":[{"startLine":1,"endLine":500}]}))
            .unwrap();
        let first = execute_default_regex(&provider, &query, &default_context(), Some(1600))
            .await
            .unwrap()
            .file;
        let calls = first.calls.unwrap();
        assert!(calls.get("nextPage").is_some(), "{view}");
        assert!(
            first.content.warnings.join(" ").contains("501-519"),
            "{view}"
        );
        let tail = &calls["readSpans"]["input"]["queries"][0];
        assert_eq!(tail["ref"], sha);
        assert_eq!(tail["view"], "content");
        assert_eq!(tail["ranges"], json!([{"startLine":501,"endLine":519}]));
    }
}

#[tokio::test]
async fn auto_pins_the_source_and_walks_the_selected_view_once() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let lines = 350;
    let body: String = (1..=lines)
        .map(|i| {
            format!(
                "        const value_{i}   =   compute({i});   // explanatory comment for {i}\n"
            )
        })
        .collect();
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents/logic.js"))
        .and(query_param("ref", sha))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"type":"file","encoding":"base64","content":STANDARD.encode(&body)}),
        ))
        .mount(&server)
        .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    octocode_test_support::mock_http::list_in_trees(&server, "a", "b", "logic.js").await;
    let mut query = json!({"owner":"a","repo":"b","path":"logic.js","ref":sha,"view":"auto"});
    let mut small = query.clone();
    small["ranges"] = json!([{"startLine":1,"endLine":3}]);
    let exact = read(&provider, small).await.file;
    assert_eq!(exact.commit_sha, sha);
    assert_eq!(exact.content.view, None);
    assert_eq!(
        exact.content.content.as_deref(),
        Some(
            body.split_inclusive('\n')
                .take(3)
                .collect::<String>()
                .as_str()
        )
    );

    query["ranges"] = json!([{"startLine":1,"endLine":lines}]);
    let mut pages = 0;
    let mut seen = Vec::new();
    loop {
        let request = serde_json::from_value(query).expect("pinned query");
        let file = execute_default_regex(&provider, &request, &default_context(), Some(5_000))
            .await
            .expect("page")
            .file;
        pages += 1;
        assert_eq!(file.commit_sha, sha);
        assert_eq!(
            file.content.view,
            Some(octocode_contract_types::ReadView::Compact)
        );
        let text = file.content.content.expect("compact source");
        assert!(text.contains("explanatory comment"), "auto keeps comments");
        for row in text.lines() {
            let (number, _, _) =
                octocode_runtime_base::response::numbered::span_row(row).expect("source row");
            seen.push(number);
        }
        assert!(pages <= seen.len() && seen.len() <= lines);
        let Some(next) = file.calls.as_ref().and_then(|calls| calls.get("nextPage")) else {
            break;
        };
        query = next["input"]["queries"][0].clone();
        assert_eq!(query["path"], "logic.js");
        assert_eq!(query["ref"], sha);
        // A compacted auto read continues as auto: the compact view would
        // drop the comments auto keeps.
        assert_eq!(query["view"], "auto");
    }
    assert!(pages > 1);
    assert_eq!(
        seen,
        (1..=u64::try_from(lines).unwrap()).collect::<Vec<_>>()
    );
    let requests = server.received_requests().await.expect("requests");
    let reads = requests
        .iter()
        .filter(|r| r.url.path().ends_with("/contents/logic.js"))
        .count();
    assert_eq!(reads, pages + 1, "one acquisition per query");
}
