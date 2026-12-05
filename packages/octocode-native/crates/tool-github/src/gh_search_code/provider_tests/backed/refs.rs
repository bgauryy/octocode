//! Ref searches: hits verified at the ref, the index commit disclosed once, rows missing at the ref.
use super::*;
use octocode_test_support::json_fixture;
use octocode_test_support::mock_http::mount_json;
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// `branch` verifies the top files at that ref: lines come from the
/// ref, a path absent there is flagged, and the page says its
/// candidates came from the default-branch index.
#[tokio::test]
async fn branch_hits_are_verified_at_the_ref_and_labeled() {
    let server = MockServer::builder().start().await;
    mount_code_search(&server).await;
    mount_ref(&server, "dev").await;
    mount_read(&server, "src/handler.py", "def wrap_app(app):\n").await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/src%2Frouting.py",
        404,
        json_fixture(r#"{"message": "Not Found"}"#),
    )
    .await;
    let out = run(
        &server,
        json_fixture(
            r#"{
                "owner": "a",
                "repo": "b",
                "keywords": ["wrap_app"],
                "ref": "dev"
            }"#,
        ),
    )
    .await
    .expect("search");
    let data = &out.data;
    // The caller's own ref is not echoed back.
    assert!(data.get("ref").is_none(), "{data}");
    assert!(data.get("indexRef").is_none(), "{data}");
    let files = data["files"].as_array().expect("files");
    let handler = files
        .iter()
        .find(|row| row["path"] == "src/handler.py")
        .expect("handler");
    assert_eq!(
        listing(handler),
        json!([octocode_runtime_base::response::numbered::fixture_rows(
            "1\tdef wrap_app(app):"
        )]),
        "{data}"
    );
    let routing = files
        .iter()
        .find(|row| row["path"] == "src/routing.py")
        .expect("routing");
    assert_eq!(routing["atRef"], false, "{data}");
    assert!(
        routing.get("matches").is_none(),
        "default-branch text is not shown as the ref: {data}"
    );
}

/// A search pinned to a non-default ref warns that its files come
/// from the default-branch index at the index commit and leads to
/// the ref's own listing first; a ref that is the default-branch head
/// adds neither.
#[tokio::test]
async fn a_non_default_ref_discloses_the_index_commit_and_leads_to_the_ref() {
    const HEAD_SHA: &str = "fedcba9876543210fedcba9876543210fedcba98";
    let server = MockServer::builder().start().await;
    mount_code_search(&server).await;
    mount_ref(&server, "dev").await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/HEAD"))
        .respond_with(ResponseTemplate::new(200).set_body_string(HEAD_SHA))
        .mount(&server)
        .await;
    mount_read(&server, "src/handler.py", "def wrap_app(app):\n").await;
    mount_read(&server, "src/routing.py", "await wrap_app(app)\n").await;
    let out = run(
        &server,
        json_fixture(
            r#"{
                "owner": "a",
                "repo": "b",
                "keywords": ["wrap_app"],
                "ref": "dev",
                "path": "src"
            }"#,
        ),
    )
    .await
    .expect("search");
    let data = &out.data;
    // What the lines show first, then the index scope that bounds an
    // absence, in one sentence that names the route in words.
    assert_eq!(
        data["warnings"],
        json_fixture(
            r#"[
                "`matches` read at dev; candidates come from the default-branch index at fedcba9, so a file matching only at dev is missing: list dev with ghStructure, read with matchString."
            ]"#
        ),
        "{data}"
    );
    let lead =
        octocode_runtime_base::test_support::checks::related_call(data, "ghStructure", |input| {
            input["queries"][0]["operation"] == "tree"
        });
    assert_eq!(lead["tool"], "ghStructure", "{data}");
    for (key, value) in [
        ("owner", "a"),
        ("repo", "b"),
        ("path", "src"),
        ("ref", TREE_SHA),
    ] {
        assert_eq!(lead["input"]["queries"][0][key], value, "{data}");
    }

    let default_head = MockServer::builder().start().await;
    mount_code_search(&default_head).await;
    mount_ref(&default_head, "main").await;
    mount_ref(&default_head, "HEAD").await;
    mount_read(&default_head, "src/handler.py", "def wrap_app(app):\n").await;
    mount_read(&default_head, "src/routing.py", "await wrap_app(app)\n").await;
    let out = run(
        &default_head,
        json_fixture(
            r#"{
                "owner": "a",
                "repo": "b",
                "keywords": ["wrap_app"],
                "ref": "main"
            }"#,
        ),
    )
    .await
    .expect("search");
    assert!(out.data.get("warnings").is_none(), "{}", out.data);
    assert!(out.data.pointer("/next/viewRepo").is_none(), "{}", out.data);
}

/// A file the index lists but the requested ref lacks offers no
/// read: the fragment came from the default branch, and reading it
/// there would cross the requested scope.
#[tokio::test]
async fn a_file_missing_at_the_requested_ref_offers_no_default_branch_read() {
    let server = MockServer::builder().start().await;
    app_rs_hit(&server).await;
    mount_ref(&server, "dev").await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/app.rs",
        404,
        json_fixture(r#"{"message": "Not Found"}"#),
    )
    .await;
    let out = run(
        &server,
        json_fixture(
            r#"{
                "owner": "a",
                "repo": "b",
                "keywords": ["wrap_app"],
                "ref": "dev"
            }"#,
        ),
    )
    .await
    .expect("search");
    let data = &out.data;
    assert_eq!(data["files"][0]["atRef"], false, "{data}");
    assert!(
        data.pointer("/next/read").is_none(),
        "no read outside the requested ref: {data}"
    );
    // The ref listing searches the moved file's name tree-wide.
    let listing =
        &octocode_runtime_base::test_support::checks::related_call(data, "ghStructure", |input| {
            input["queries"][0]["operation"] == "tree"
        })["input"]["queries"][0];
    assert_eq!(
        listing["include"],
        json_fixture(r#"["**/app.rs"]"#),
        "{data}"
    );
    assert_eq!(listing["ref"], TREE_SHA, "{data}");
    assert!(listing.get("path").is_none(), "{data}");

    // The file exists at the ref but no line holds the keyword.
    let unmatched = MockServer::builder().start().await;
    app_rs_hit(&unmatched).await;
    mount_ref(&unmatched, "dev").await;
    mount_read(&unmatched, "app.rs", "fn renamed() {}\n").await;
    let out = run(
        &unmatched,
        json_fixture(
            r#"{
                "owner": "a",
                "repo": "b",
                "keywords": ["wrap_app"],
                "ref": "dev"
            }"#,
        ),
    )
    .await
    .expect("search");
    // The file exists at the ref but no line holds the keyword: the path
    // is at the ref (no `atRef:false`), its hit count there is 0, and the
    // default-branch fragment is not shown as the ref's text.
    let row = &out.data["files"][0];
    assert!(row.get("atRef").is_none(), "{}", out.data);
    assert_eq!(row["matchCount"], 0, "{}", out.data);
    assert!(row.get("matches").is_none(), "{}", out.data);
    assert!(out.data.pointer("/next/read").is_none(), "{}", out.data);
}

/// A path-only page at a ref carries the same ref facts as a full page: the
/// row's file is looked up at the ref's commit, so a file the ref lacks says
/// `atRef: false` and the page's rows name the resolved commit.
#[tokio::test]
async fn path_only_rows_at_a_ref_carry_the_ref_verification() {
    let server = MockServer::builder().start().await;
    app_rs_hit(&server).await;
    mount_ref(&server, "dev").await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/app.rs",
        404,
        json_fixture(r#"{"message": "Not Found"}"#),
    )
    .await;
    let query = |fields: &str| {
        json_fixture(&format!(
            r#"{{"owner":"a","repo":"b","keywords":["wrap_app"],"ref":"dev"{fields}}}"#
        ))
    };
    let full = run(&server, query("")).await.expect("full");
    let path_only = run(&server, query(r#","fields":["path"]"#))
        .await
        .expect("path only");
    let (full, path_only) = (&full.data, &path_only.data);
    assert_eq!(path_only["files"][0]["atRef"], false, "{path_only}");
    assert_eq!(path_only["files"][0]["atRef"], full["files"][0]["atRef"]);
    let (full_row, row) = (&full["files"][0], &path_only["files"][0]);
    assert_eq!(row["commitSha"], TREE_SHA, "{path_only}");
    assert_eq!(row["commitSha"], full_row["commitSha"], "{path_only}");

    // A file the ref has is not marked absent, and the commit is stated.
    let present = MockServer::builder().start().await;
    app_rs_hit(&present).await;
    mount_ref(&present, "dev").await;
    mount_read(&present, "app.rs", "fn wrap_app() {}\n").await;
    let out = run(&present, query(r#","fields":["path"]"#))
        .await
        .expect("present");
    assert!(out.data["files"][0].get("atRef").is_none(), "{}", out.data);
    assert_eq!(out.data["files"][0]["commitSha"], TREE_SHA, "{}", out.data);
}

/// A default-branch page reads every row's hit lines, not only the
/// top files: no row is a fragment without line numbers.
#[tokio::test]
async fn every_row_of_a_default_branch_page_has_numbered_lines() {
    let server = MockServer::builder().start().await;
    let names = ["a", "b", "c", "d", "e", "f", "g"];
    wrap_app_hits(&server, &names).await;
    mount_ref(&server, "HEAD").await;
    // Distinct bodies: rows with identical evidence would list once.
    for name in names {
        mount_read(
            &server,
            &format!("src/{name}.rs"),
            &format!("fn wrap_app() {{}} // {name}\n"),
        )
        .await;
    }
    let out = run(
        &server,
        json_fixture(r#"{"owner": "a", "repo": "b", "keywords": ["wrap_app"]}"#),
    )
    .await
    .expect("search");
    let files = out.data["files"].as_array().expect("files");
    assert_eq!(files.len(), names.len(), "{}", out.data);
    for (row, name) in files.iter().zip(names) {
        assert_eq!(
            listing(row),
            json!([octocode_runtime_base::response::numbered::fixture_rows(
                &format!("1\tfn wrap_app() {{}} // {name}")
            )]),
            "{row}"
        );
        assert!(row.get("fragments").is_none(), "{row}");
    }
}

/// With `branch`, every row of the page is read at the ref, not only
/// the top files: each has numbered `lines`, or `matchCount:0` (the file
/// is at the ref without the hit), or `lineResolved:false` with a read of
/// its keyword lines at the ref. No row shows default-branch index
/// text as the ref's.
#[tokio::test]
async fn every_row_of_a_ref_page_is_read_at_the_ref() {
    let server = MockServer::builder().start().await;
    let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
    wrap_app_hits(&server, &names).await;
    mount_ref(&server, "dev").await;
    for name in &names[..6] {
        mount_read(
            &server,
            &format!("src/{name}.rs"),
            &format!("\nfn wrap_app() {{}} // {name}\n"),
        )
        .await;
    }
    mount_read(&server, "src/g.rs", "fn renamed() {}\n").await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents/src%2Fh.rs"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let out = run(
        &server,
        json_fixture(
            r#"{
                "owner": "a",
                "repo": "b",
                "keywords": ["wrap_app"],
                "ref": "dev"
            }"#,
        ),
    )
    .await
    .expect("search");
    let data = &out.data;
    let files = data["files"].as_array().expect("files");
    assert_eq!(files.len(), names.len(), "{data}");
    for row in &files[..6] {
        assert!(row.get("fragments").is_none(), "{row}");
    }
    for (row, name) in files[..6].iter().zip(names) {
        assert_eq!(
            listing(row),
            json!([octocode_runtime_base::response::numbered::fixture_rows(
                &format!("2\tfn wrap_app() {{}} // {name}")
            )]),
            "{row}"
        );
    }
    assert_eq!(files[6]["matchCount"], 0, "{data}");
    assert!(files[6].get("atRef").is_none(), "{data}");
    assert_eq!(files[7]["lineResolved"], false, "{data}");
    let reads = data["next"]
        .as_object()
        .expect("next")
        .values()
        .filter(|read| read["input"]["queries"][0]["path"] == "src/h.rs")
        .collect::<Vec<_>>();
    assert_eq!(reads.len(), 1, "{data}");
    assert_eq!(reads[0]["input"]["queries"][0]["ref"], TREE_SHA, "{data}");
}

/// Each page of a ref search can be read on its own, so each discloses the
/// default-branch index; the head the first page read rides the
/// continuation, so the walk asks for it once.
#[tokio::test]
async fn the_index_warning_is_stated_on_every_ref_page() {
    let server = MockServer::builder().start().await;
    // GitHub's pages: one file per narrow page, all three on a wide one.
    let files = ["a.rs", "b.rs", "c.rs"];
    let pages = files
        .iter()
        .enumerate()
        .map(|(at, file)| ((at + 1).to_string(), "1", vec![code_item(file)]))
        .chain([("1".to_owned(), "100", files.map(code_item).to_vec())]);
    for (page, per_page, items) in pages {
        Mock::given(method("GET"))
            .and(path("/api/v3/search/code"))
            .and(query_param("page", page.as_str()))
            .and(query_param("per_page", per_page))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "total_count":3,"incomplete_results":false,"items":items
            })))
            .mount(&server)
            .await;
    }
    mount_ref(&server, "dev").await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/HEAD"))
        .respond_with(ResponseTemplate::new(200).set_body_string("f".repeat(40)))
        .expect(1)
        .mount(&server)
        .await;
    for file in ["a.rs", "b.rs", "c.rs"] {
        mount_read(&server, file, "needle\n").await;
    }
    let mut query = json_fixture(
        r#"{
            "owner": "a",
            "repo": "b",
            "keywords": ["needle"],
            "ref": "dev",
            "limit": 1
        }"#,
    );
    for page in [1, 2] {
        let out = match run(&server, query.clone()).await {
            Ok(out) => out,
            Err(error) => {
                let seen = server.received_requests().await.unwrap_or_default();
                let seen = seen.iter().map(|r| r.url.to_string()).collect::<Vec<_>>();
                panic!("page {page}: {error:?}; requests {seen:#?}")
            }
        };
        query = serde_json::to_value(super::super::next_page(&out)).expect("query");
        let warned = out.data["warnings"]
            .to_string()
            .contains("default-branch index");
        assert!(warned, "page {page}: {}", out.data);
    }
}

/// An empty code search on a non-default `ref` with a directory `path` still
/// offers runnable `ghStructure` (`viewRepo`) and `ghCloneRepo` (`cloneRef`)
/// recovery leads so files existing only on that branch are reachable.
#[tokio::test]
async fn empty_non_default_ref_search_offers_tree_and_clone_leads() {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count": 0,
            "incomplete_results": false,
            "items": []
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "full_name": "a/b",
            "default_branch": "main",
            "archived": false
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents/src"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"name": "only_on_dev.rs", "path": "src/only_on_dev.rs", "type": "file", "size": 12}
        ])))
        .mount(&server)
        .await;
    let out = run(
        &server,
        json_fixture(
            r#"{
                "owner": "a",
                "repo": "b",
                "keywords": ["only_on_dev"],
                "ref": "dev",
                "path": "src"
            }"#,
        ),
    )
    .await
    .expect("empty ref search");
    let data = &out.data;
    assert_eq!(out.status, Some("empty"));
    let tree =
        octocode_runtime_base::test_support::checks::related_call(data, "ghStructure", |input| {
            input["queries"][0]["operation"] == "tree"
        });
    assert_eq!(tree["input"]["queries"][0]["ref"], "dev", "{data}");
    assert_eq!(tree["input"]["queries"][0]["path"], "src", "{data}");
    let clone =
        octocode_runtime_base::test_support::checks::related_call(data, "ghCloneRepo", |input| {
            input["queries"][0]["ref"] == "dev"
        });
    assert_eq!(
        clone["input"]["queries"][0]["paths"],
        json!(["src"]),
        "{data}"
    );
}
