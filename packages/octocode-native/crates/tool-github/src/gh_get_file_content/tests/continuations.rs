//! Continuations: default-view fields, unsized pages, the published row and unknown windows.
use super::*;
use octocode_test_support::json_fixture;

/// Continuations and leads carry only fields that change the read: the
/// default view (`fullContent` off, raw `minify: none`, sent or not) is
/// omitted, a chosen `minify: standard` is kept, and a whole-file read
/// pages without `fullContent` in the raw view its first page used.
#[tokio::test]
async fn continuations_omit_default_view_fields() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let body: String = (1..=6000).map(|i| format!("line of text {i}\n")).collect();
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/big.txt",
        200,
        serde_json::json!({"type":"file","encoding":"base64","content":STANDARD.encode(&body)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let base = serde_json::json!({"owner":"a","repo":"b","path":"big.txt","ref":sha});
    for (view, reads) in [
        ("content", octocode_contract_types::ReadView::Content),
        ("compact", octocode_contract_types::ReadView::Compact),
    ] {
        let mut query = base.clone();
        query["view"] = json!(view);
        let result = read(&provider, query).await;
        let next = result.file.calls.expect("continuation");
        let page = &next["nextPage"]["input"]["queries"][0];
        assert_eq!(
            octocode_tools_shared::test_support::read_view(
                octocode_runtime_base::id::ToolId::GhGetFileContent,
                page
            ),
            reads
        );
        assert_eq!(page["ref"], sha);
        assert!(
            page["readProgress"]["offset"]
                .as_u64()
                .is_some_and(|offset| offset > 0)
        );
        assert!(page.get("length").is_none());
    }
}

/// An unsized page is paged as localFetch pages it: every later page's
/// continuation stays unsized (no injected `length`), and the chain
/// still reaches the file's end.
#[tokio::test]
async fn unsized_page_continuations_stay_unsized() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let body: String = (1..=6000).map(|i| format!("line of text {i}\n")).collect();
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/big.txt",
        200,
        serde_json::json!({"type":"file","encoding":"base64","content":STANDARD.encode(&body)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let mut query = serde_json::json!({"owner":"a","repo":"b","path":"big.txt","ref":sha});
    let mut pages = 0;
    loop {
        let result = read(&provider, query.clone()).await;
        pages += 1;
        let Some(next) = result.file.calls.clone() else {
            break;
        };
        let page = next["nextPage"]["input"]["queries"][0].clone();
        assert!(page.get("length").is_none(), "page {pages}: {next}");
        assert!(page.get("unit").is_none(), "page {pages}: {next}");
        assert!(pages < 100, "the chain never ends: {next}");
        query = page;
    }
    assert!(pages > 2, "the file spans several pages");
}

/// A GitHub row is cut in the unit the response page counts: the row as
/// published (the repository, commit and rewritten continuations beside the
/// shared read, measured, never estimated). A row whose published size is
/// its window arrives whole; one char less pages, and every page of the walk
/// publishes within its window.
#[tokio::test]
async fn a_github_row_that_fits_its_window_as_published_arrives_whole() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let body: String = (1..=200)
        .map(|i| format!("line {i:03} of text\n"))
        .collect();
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/src%2Flib.rs",
        200,
        json!({"type":"file","encoding":"base64","content":STANDARD.encode(&body)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let query = |fields: Value| -> GhGetFileContentQuery {
        let mut row = json!({"owner":"a","repo":"b","path":"src/lib.rs","ref":sha});
        for (key, value) in fields.as_object().into_iter().flatten() {
            row[key] = value.clone();
        }
        serde_json::from_value(row).expect("query")
    };
    let published = |row: &GhGetFileContentResult| {
        octocode_runtime_base::response::read_share::published_chars(
            &serde_json::to_value(row).expect("row"),
        )
        .row
    };
    let pages_on = |row: &GhGetFileContentResult| {
        row.file
            .calls
            .as_ref()
            .and_then(|next| next.get("nextPage"))
            .cloned()
    };
    let read = |query: GhGetFileContentQuery, window: usize| {
        let provider = &provider;
        async move {
            execute_default_regex(provider, &query, &default_context(), Some(window))
                .await
                .expect("read")
        }
    };
    let whole = read(query(json!({})), 1 << 20).await;
    assert!(
        pages_on(&whole).is_none(),
        "one page: {:?}",
        whole.file.calls
    );
    let size = published(&whole);
    let fitted = read(query(json!({})), size).await;
    assert!(
        pages_on(&fitted).is_none(),
        "a {size}-char row at a {size}-char window pages: {:?}",
        fitted.file.content.pagination
    );
    assert_eq!(fitted.file.content.content, whole.file.content.content);
    // One char less: the row pages, and each page fits its window.
    let window = size - 1;
    let mut page = query(json!({}));
    let mut walked = String::new();
    for pages in 1.. {
        let row = read(page.clone(), window).await;
        assert!(
            published(&row) <= window,
            "page {pages}: {} > {window}",
            published(&row)
        );
        walked.push_str(row.file.content.content.as_deref().unwrap_or_default());
        let Some(next) = pages_on(&row) else {
            assert!(pages > 1, "the row over its window pages");
            break;
        };
        page = serde_json::from_value(next["input"]["queries"][0].clone()).expect("next page");
        assert!(pages < 100, "the walk ends");
    }
    assert_eq!(walked, body);
}

/// A minified read of ordinary comments is empty because the view
/// removed every line, not because the coordinates are wrong: it says so
/// and leads to the same read as is at the read commit.
#[tokio::test]
async fn a_minified_comment_range_leads_to_the_read_as_is() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let source = format!(
        "// incidental one\n// incidental two\n/// # Safety\n/// Use only with a valid pointer.\n{}",
        "pub fn f() {}\n".repeat(20)
    );
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/src%2Flib.rs",
        200,
        serde_json::json!({"type":"file","encoding":"base64","content":STANDARD.encode(&source)}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let read = run_default(
        &provider,
        serde_json::json!({"owner":"a","repo":"b","path":"src/lib.rs","ref":sha,
            "view":"compact","ranges":[{"startLine": 1, "endLine": 2}]}),
    )
    .await
    .unwrap_or_else(|failure| panic!("{}", failure.message));
    let data = &read.data;
    assert_eq!(data["content"], "", "{data}");
    assert!(
        data["hints"].as_array().is_some_and(|hints| hints
            .iter()
            .any(|h| h.as_str().is_some_and(|h| h.contains("compact")))),
        "{data}"
    );
    let row = &octocode_runtime_base::test_support::checks::related_call(
        data,
        "ghGetFileContent",
        |_| true,
    )["input"]["queries"][0];
    assert_eq!(
        octocode_runtime_base::test_support::checks::related_call(data, "ghGetFileContent", |_| {
            true
        })["tool"],
        "ghGetFileContent",
        "{data}"
    );
    assert_eq!(
        octocode_tools_shared::test_support::read_view(
            octocode_runtime_base::id::ToolId::GhGetFileContent,
            row
        ),
        octocode_contract_types::ReadView::Content,
        "{data}"
    );
    assert_eq!(
        row["ranges"],
        json_fixture(r#"[{"startLine": 1, "endLine": 2}]"#),
        "{data}"
    );
    assert_eq!(row["ref"], sha, "{data}");
    assert!(data["next"].get("findCode").is_none(), "{data}");

    // Rust documentation shares the same commit and source. Keep its text
    // even when adjacent implementation comments disappear.
    let docs = run_default(
        &provider,
        serde_json::json!({"owner":"a","repo":"b","path":"src/lib.rs","ref":sha,
            "view":"compact","ranges":[{"startLine": 1, "endLine": 4}]}),
    )
    .await
    .unwrap_or_else(|failure| panic!("{}", failure.message));
    assert_eq!(
        docs.data["content"],
        octocode_runtime_base::response::numbered::fixture_rows(
            "3\t/// # Safety\n4\t/// Use only with a valid pointer.\n"
        ),
    );
}
