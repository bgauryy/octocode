//! A repeat search reads no file twice: a read is pinned to the commit the
//! index matched, so the transport keeps its answer for good
//! ([`octocode_github::SavedAnswers`]) and a new commit is read again.
use super::*;
use crate::gh_shared::test_support::mock_endpoint;
use octocode_github::{GitHubBudget, GitHubProvider, GitHubTransport, RetryPolicy};
use std::sync::Arc;

const NEXT_SHA: &str = "89abcdef0123456789abcdef0123456789abcdef";

/// A provider whose transport keeps answers, as a persistent runtime does.
fn keeping_provider(server: &MockServer) -> GitHubProvider {
    let mut transport = GitHubTransport::new(
        mock_endpoint(server),
        RetryPolicy {
            max_attempts: 1,
            ..Default::default()
        },
        GitHubBudget::relaxed(),
    )
    .expect("transport");
    transport.set_saved_answers(Some(Arc::new(
        octocode_providers::saved_answers::KeptAnswers::new(None),
    )));
    GitHubProvider::new(transport)
}

/// One hit of `keyword` in `app.rs`, indexed at `commit`.
async fn mount_hit(server: &MockServer, keyword: &str, commit: &str) {
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .and(query_param_contains("q", keyword))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count":1,"incomplete_results":false,"items":[
                {"name":"app.rs","path":"app.rs","sha":"blob1",
                 "html_url":format!("https://github.com/a/b/blob/{commit}/app.rs"),
                 "repository":{"full_name":"a/b","html_url":"https://x","url":"https://x"}}
            ]
        })))
        .mount(server)
        .await;
}

async fn search(provider: &GitHubProvider, keyword: &str) -> serde_json::Value {
    let query: GhSearchCodeQuery =
        serde_json::from_value(json!({"owner":"a","repo":"b","keywords":[keyword]}))
            .expect("query");
    execute(
        provider,
        &query,
        &default_context(),
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
    )
    .await
    .expect("search")
    .data
}

async fn content_requests(server: &MockServer) -> usize {
    server
        .received_requests()
        .await
        .expect("recorded")
        .iter()
        .filter(|request| request.url.path().contains("/contents/"))
        .count()
}

#[tokio::test]
async fn a_repeat_reads_no_file_and_a_new_commit_reads_it_again() {
    let server = MockServer::builder().start().await;
    mount_hit(&server, "alpha", SHA).await;
    mount_hit(&server, "beta", NEXT_SHA).await;
    octocode_test_support::mock_http::list_in_trees(&server, "a", "b", "app.rs").await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/contents/app.rs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type":"file","encoding":"base64",
            "content":STANDARD.encode("fn alpha() {}\nfn beta() {}\n")
        })))
        .mount(&server)
        .await;
    let provider = keeping_provider(&server);

    let first = search(&provider, "alpha").await;
    assert_eq!(
        first["files"][0]["matches"],
        json!([octocode_runtime_base::response::numbered::fixture_rows(
            "1\tfn alpha() {}"
        )])
    );
    assert_eq!(content_requests(&server).await, 1, "{first}");

    let repeat = search(&provider, "alpha").await;
    assert_eq!(repeat["files"], first["files"]);
    assert_eq!(
        content_requests(&server).await,
        1,
        "the same hit at the same commit is not read again: {repeat}"
    );

    let moved = search(&provider, "beta").await;
    assert_eq!(moved["files"][0]["commitSha"], NEXT_SHA, "{moved}");
    assert_eq!(
        content_requests(&server).await,
        2,
        "a hit indexed at another commit is read again: {moved}"
    );
}

/// The git object id of a blob holding `text`.
fn oid(text: &str) -> String {
    use sha1::Digest as _;
    let mut digest = sha1::Sha1::new();
    digest.update(format!("blob {}\0", text.len()).as_bytes());
    digest.update(text.as_bytes());
    hex::encode(digest.finalize())
}

/// GraphQL answering `object(expression:)` reads of `files` at [`SHA`]: each
/// file's blob and each folder's entries, as GitHub answers them.
fn graphql_files(
    files: &'static [(&'static str, &'static str)],
) -> impl Fn(&wiremock::Request) -> ResponseTemplate {
    move |request: &wiremock::Request| {
        let body: serde_json::Value = serde_json::from_slice(&request.body).expect("body");
        let mut repository = serde_json::Map::new();
        for (alias, expression) in body["variables"].as_object().expect("variables") {
            let Some(expression) = expression
                .as_str()
                .filter(|_| alias.starts_with('f') || alias.starts_with('d'))
            else {
                continue;
            };
            let at = expression.strip_prefix(SHA).unwrap_or_default();
            let answer = if alias.starts_with('f') {
                let path = at.trim_start_matches(':');
                files
                    .iter()
                    .find(|(file, _)| *file == path)
                    .map_or(json!(null), |(_, text)| {
                        json!({"oid": oid(text), "byteSize": text.len(), "isBinary": false,
                           "isTruncated": false, "text": text})
                    })
            } else {
                let dir = at.trim_start_matches(':');
                let entries = files
                    .iter()
                    .filter_map(|(file, text)| {
                        let name = if dir.is_empty() { Some(*file) } else { file.strip_prefix(&format!("{dir}/")) }?;
                        (!name.contains('/')).then(|| json!({"name": name, "mode": 0o100_644, "type": "blob", "oid": oid(text)}))
                    })
                    .collect::<Vec<_>>();
                if dir.is_empty() {
                    json!({"tree": {"entries": entries}})
                } else {
                    json!({"entries": entries})
                }
            };
            repository.insert(alias.clone(), answer);
        }
        // One repository: its document reads it as `r0`.
        ResponseTemplate::new(200).set_body_json(json!({"data": {"r0": repository}}))
    }
}

/// A page of hit files is read in one GraphQL request with its folders'
/// trees (no REST tree or contents read), lists the same lines as REST, and
/// a later read of a hit at its commit sends nothing.
#[tokio::test]
async fn a_page_of_hits_is_read_in_one_graphql_request() {
    static FILES: &[(&str, &str)] = &[
        ("app.rs", "fn alpha() {}\n"),
        ("src/a.rs", "// alpha one\nfn x() {}\n"),
        ("src/b.rs", "fn y() {}\nlet alpha = 1;\n"),
    ];
    let server = MockServer::builder().start().await;
    let items = FILES
        .iter()
        .map(|(file, _)| {
            json!({"name": file, "path": file, "sha": oid(file),
                   "html_url": format!("https://github.com/a/b/blob/{SHA}/{file}"),
                   "repository": {"full_name": "a/b", "html_url": "https://x", "url": "https://x"}})
        })
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({"total_count": 3, "incomplete_results": false, "items": items}),
            ),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(graphql_files(FILES))
        .mount(&server)
        .await;
    let provider = keeping_provider(&server);
    let data = search(&provider, "alpha").await;
    let lines = data["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|row| {
            (
                row["path"].clone(),
                crate::test_support::backed::listing(row),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            (
                json!("app.rs"),
                json!([octocode_runtime_base::response::numbered::fixture_rows(
                    "1\tfn alpha() {}"
                )])
            ),
            (
                json!("src/a.rs"),
                json!([octocode_runtime_base::response::numbered::fixture_rows(
                    "1\t// alpha one"
                )])
            ),
            (
                json!("src/b.rs"),
                json!([octocode_runtime_base::response::numbered::fixture_rows(
                    "2\tlet alpha = 1;"
                )])
            ),
        ],
        "{data}"
    );
    let asked = server.received_requests().await.expect("recorded");
    let rest_reads = asked
        .iter()
        .filter(|request| {
            request.url.path().contains("/contents/") || request.url.path().contains("/git/")
        })
        .count();
    let graphql = asked
        .iter()
        .filter(|request| request.url.path() == "/api/graphql")
        .count();
    assert_eq!((graphql, rest_reads), (1, 0), "{asked:?}");
    // A ghGetFileContent read of a hit at its commit is answered as kept.
    let read = provider
        .get_file_bytes(
            &octocode_github::ContentRequest {
                owner: "a".into(),
                repo: "b".into(),
                path: "src/b.rs".into(),
                reference: Some(SHA.into()),
            },
            &default_context(),
        )
        .await
        .expect("read");
    assert_eq!(read.bytes.as_ref(), b"fn y() {}\nlet alpha = 1;\n");
    assert_eq!(
        server.received_requests().await.expect("recorded").len(),
        asked.len()
    );
}

/// A secret on a hit line of a file read by GraphQL is redacted in the served
/// `"<line>:<text>"` entry, exactly as the REST read's lines are: the
/// GraphQL text is the file's own bytes, kept as its contents answer and
/// sealed by the same pass. The kept scan of a repeat serves the same
/// redacted lines.
#[tokio::test]
async fn a_secret_on_a_graphql_read_hit_line_is_redacted_in_the_served_string() {
    static FILES: std::sync::OnceLock<Vec<(&'static str, &'static str)>> =
        std::sync::OnceLock::new();
    let files: &'static [(&'static str, &'static str)] = FILES.get_or_init(|| {
        let secret: &'static str = octocode_test_support::kept::<str>(format!(
            "fn x() {{}}\nlet alpha = \"ghp_{}\";\n",
            "Zq7".repeat(12)
        ));
        vec![("app.rs", secret), ("src/a.rs", "// alpha\n")]
    });
    let server = MockServer::builder().start().await;
    let items = files
        .iter()
        .map(|(file, _)| {
            json!({"name": file, "path": file, "sha": oid(file),
                   "html_url": format!("https://github.com/a/b/blob/{SHA}/{file}"),
                   "repository": {"full_name": "a/b", "html_url": "https://x", "url": "https://x"}})
        })
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({"total_count": 2, "incomplete_results": false, "items": items}),
            ),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(graphql_files(files))
        .mount(&server)
        .await;
    let provider = keeping_provider(&server);
    let query: GhSearchCodeQuery =
        serde_json::from_value(json!({"owner":"a","repo":"b","keywords":["alpha"]}))
            .expect("query");
    let security = octocode_runtime_base::security::ContentSecurity::new();
    for round in ["first", "repeat"] {
        let data = execute(
            &provider,
            &query,
            &default_context(),
            &security,
            &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
        )
        .await
        .expect("search")
        .data;
        let app = data["files"]
            .as_array()
            .expect("files")
            .iter()
            .find(|row| row["path"] == "app.rs")
            .unwrap_or_else(|| panic!("{round}: {data}"));
        let line = app["matches"][0].as_str().expect("a numbered-line entry");
        assert_eq!(
            octocode_runtime_base::response::numbered::numbered_row(line).map(|row| row.line),
            Some(2),
            "{round}: {line}"
        );
        assert!(
            !line.contains("ghp_"),
            "{round}: the secret is served: {line}"
        );
        assert!(line.contains("let alpha = "), "{round}: {line}");
    }
    let graphql = server
        .received_requests()
        .await
        .expect("recorded")
        .iter()
        .filter(|request| request.url.path() == "/api/graphql")
        .count();
    assert_eq!(graphql, 1, "the repeat read nothing again");
}

/// A secret only the context detector finds (a `password = "…"` value, no
/// token shape) on a hit line of a GraphQL-read file never reaches the served
/// `"<line>:<text>"` entry, on the first call or on the kept-scan repeat.
#[tokio::test]
async fn a_context_detected_secret_on_a_hit_line_is_redacted_in_the_served_string() {
    const VALUE: &str = "Kx9mVb2Qp7Lr4Tz8Wn3";
    static FILES: std::sync::OnceLock<Vec<(&'static str, &'static str)>> =
        std::sync::OnceLock::new();
    let line = format!("let password = \"{VALUE}\"; // alpha");
    use octocode_runtime_base::security::scan::ContentScan as _;
    let security = octocode_runtime_base::security::ContentSecurity::new();
    // The detector fires on the bare line: by context, not by a token shape.
    let (bare, _) = security
        .sanitize(&line, std::path::Path::new("conf.rs"))
        .expect("sanitized");
    assert!(!bare.contains(VALUE), "the context detector fires: {bare}");
    let files: &'static [(&'static str, &'static str)] = FILES.get_or_init(|| {
        let text: &'static str =
            octocode_test_support::kept::<str>(format!("fn x() {{}}\n{line}\n"));
        vec![("conf.rs", text)]
    });
    let server = MockServer::builder().start().await;
    let items = files
        .iter()
        .map(|(file, _)| {
            json!({"name": file, "path": file, "sha": oid(file),
                   "html_url": format!("https://github.com/a/b/blob/{SHA}/{file}"),
                   "repository": {"full_name": "a/b", "html_url": "https://x", "url": "https://x"}})
        })
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({"total_count": 1, "incomplete_results": false, "items": items}),
            ),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(graphql_files(files))
        .mount(&server)
        .await;
    let provider = keeping_provider(&server);
    let query: GhSearchCodeQuery =
        serde_json::from_value(json!({"owner":"a","repo":"b","keywords":["alpha"]}))
            .expect("query");
    for round in ["first", "repeat"] {
        let data = execute(
            &provider,
            &query,
            &default_context(),
            &security,
            &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
        )
        .await
        .expect("search")
        .data;
        let served = data["files"][0]["matches"][0]
            .as_str()
            .unwrap_or_else(|| panic!("{round}: a numbered-line entry: {data}"));
        assert_eq!(
            octocode_runtime_base::response::numbered::numbered_row(served).map(|row| row.line),
            Some(2),
            "{round}: {served}"
        );
        assert!(served.contains("let password = "), "{round}: {served}");
        assert!(
            !data.to_string().contains(VALUE),
            "{round}: the value is served: {data}"
        );
    }
}

/// A page shown in a response window reads its first files in one round:
/// one GraphQL request reads as many files as the first rows a window
/// shows cost in latency, so ten hits that fit are read in one request, not
/// in growing batches of three and six (2026-12-04: 4.7–5.8 s cold pages).
#[tokio::test]
async fn a_windowed_page_of_ten_hits_is_read_in_one_graphql_request() {
    static FILES: &[(&str, &str)] = &[
        ("a0.rs", "fn alpha0() {}\n"),
        ("a1.rs", "fn alpha1() {}\n"),
        ("a2.rs", "fn alpha2() {}\n"),
        ("a3.rs", "fn alpha3() {}\n"),
        ("a4.rs", "fn alpha4() {}\n"),
        ("a5.rs", "fn alpha5() {}\n"),
        ("a6.rs", "fn alpha6() {}\n"),
        ("a7.rs", "fn alpha7() {}\n"),
        ("a8.rs", "fn alpha8() {}\n"),
        ("a9.rs", "fn alpha9() {}\n"),
    ];
    let server = MockServer::builder().start().await;
    let items = FILES
        .iter()
        .map(|(file, _)| {
            json!({"name": file, "path": file, "sha": oid(file),
                   "html_url": format!("https://github.com/a/b/blob/{SHA}/{file}"),
                   "repository": {"full_name": "a/b", "html_url": "https://x", "url": "https://x"}})
        })
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"total_count": FILES.len(), "incomplete_results": false, "items": items}),
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(graphql_files(FILES))
        .mount(&server)
        .await;
    let provider = keeping_provider(&server);
    let query: GhSearchCodeQuery =
        serde_json::from_value(json!({"owner": "a", "repo": "b", "keywords": ["alpha"]}))
            .expect("query");
    let context = default_context();
    let out = super::super::run(
        &provider,
        &query,
        Ok(&context),
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
        Some(100_000),
    )
    .await
    .expect("a page");
    assert_eq!(paths_of(&out).len(), FILES.len(), "{}", out.data);
    let asked = server.received_requests().await.expect("recorded");
    let per_kind = |kind: &str| {
        asked
            .iter()
            .filter(|request| request.url.path() == kind)
            .count()
    };
    assert_eq!(
        (per_kind("/api/v3/search/code"), per_kind("/api/graphql")),
        (1, 1),
        "one search and one read round: {asked:?}"
    );
}

/// The bodies of a 100-file page, `f00.rs` … `f99.rs`, each with one hit.
static HUNDRED: std::sync::LazyLock<Vec<(String, String)>> = std::sync::LazyLock::new(|| {
    (0..100)
        .map(|n| (format!("f{n:02}.rs"), format!("fn alpha{n}() {{}}\n")))
        .collect()
});
static HUNDRED_FILES: std::sync::LazyLock<Vec<(&'static str, &'static str)>> =
    std::sync::LazyLock::new(|| {
        HUNDRED
            .iter()
            .map(|(name, body)| (name.as_str(), body.as_str()))
            .collect()
    });

/// In the second window (20 rows), ten already cached files must
/// leave ten slots for new hits. The last hit then needs no network
/// request when the agent follows it to the pinned source.
#[tokio::test]
async fn a_partially_cached_page_reserves_graphql_slots_for_cold_hits() {
    let server = MockServer::builder().start().await;
    let count = octocode_github::FILES_PER_REQUEST;
    let files = &HUNDRED_FILES[..3 * count];
    let items = files
        .iter()
        .map(|(file, text)| {
            json!({"name": file, "path": file, "sha": oid(text),
               "html_url": format!("https://github.com/a/b/blob/{SHA}/{file}"),
               "repository": {"full_name": "a/b", "html_url": "https://x", "url": "https://x"}})
        })
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"total_count": items.len(), "incomplete_results": false, "items": items}),
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(graphql_files(files))
        .mount(&server)
        .await;
    let provider = keeping_provider(&server);
    let paths = files[..2 * count]
        .iter()
        .map(|(file, _)| (*file).to_owned())
        .collect::<Vec<_>>();
    let group = octocode_github::FilesAtCommit {
        owner: "a",
        repo: "b",
        commit: SHA,
        paths: &paths,
    };
    assert!(
        provider
            .warm_files_at_commits(&[group], &default_context())
            .await
            .is_none()
    );
    let before = server.received_requests().await.expect("recorded").len();
    let query = serde_json::from_value(
        json!({"owner": "a", "repo": "b", "keywords": ["alpha"], "limit": files.len()}),
    )
    .expect("query");
    let out = super::super::run(
        &provider,
        &query,
        Ok(&default_context()),
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
        Some(400_000),
    )
    .await
    .expect("search");
    let rows = out.data["files"].as_array().expect("files");
    assert_eq!(rows.len(), files.len());
    for (row, (path, text)) in rows.iter().zip(files) {
        assert_eq!(row["path"], *path);
        assert!(
            row["matches"][0]
                .as_str()
                .is_some_and(|line| line.contains(text.trim_end())),
            "{row}"
        );
    }
    let (file, text) = files.last().expect("last file");
    let read = provider
        .get_file_bytes(
            &octocode_github::ContentRequest {
                owner: "a".into(),
                repo: "b".into(),
                path: (*file).into(),
                reference: Some(SHA.into()),
            },
            &default_context(),
        )
        .await
        .expect("pinned read");
    assert_eq!(read.bytes.as_ref(), text.as_bytes());
    let requests = server.received_requests().await.expect("recorded");
    let routes = requests[before..]
        .iter()
        .map(|request| request.url.path())
        .collect::<Vec<_>>();
    assert_eq!(routes, ["/api/v3/search/code", "/api/graphql"]);
}

/// A REST contents answer of [`HUNDRED`] by path, after `delay`, recording
/// when each request arrived.
struct TimedContents {
    delay: Duration,
    arrivals: Arc<std::sync::Mutex<Vec<std::time::Instant>>>,
}

impl wiremock::Respond for TimedContents {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
        self.arrivals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(std::time::Instant::now());
        let name = request.url.path().rsplit('/').next().unwrap_or_default();
        let body = HUNDRED
            .iter()
            .find(|(file, _)| file == name)
            .map_or("", |(_, body)| body.as_str());
        ResponseTemplate::new(200)
            .set_delay(self.delay)
            .set_body_json(
                json!({"type":"file","encoding":"base64","content":STANDARD.encode(body)}),
            )
    }
}

/// A 100-file page reads its bodies at once: GraphQL requests go one at a
/// time, so one request a read round warms its first files and REST reads
/// the rest beside it, overlapping (2026-12-04: a cold 100-file page took
/// 34-47 s in ten serial GraphQL requests). No code search is sent beyond
/// the page's own.
#[tokio::test]
async fn a_hundred_file_page_reads_its_bodies_in_parallel() {
    let server = MockServer::builder().start().await;
    let items = HUNDRED_FILES
        .iter()
        .map(|(file, text)| {
            json!({"name": file, "path": file, "sha": oid(text),
                   "html_url": format!("https://github.com/a/b/blob/{SHA}/{file}"),
                   "repository": {"full_name": "a/b", "html_url": "https://x", "url": "https://x"}})
        })
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"total_count": 100, "incomplete_results": false, "items": items}),
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(graphql_files(HUNDRED_FILES.as_slice()))
        .mount(&server)
        .await;
    for (file, _) in HUNDRED_FILES.iter() {
        octocode_test_support::mock_http::list_in_trees(&server, "a", "b", file).await;
    }
    let delay = Duration::from_millis(200);
    let arrivals = Arc::new(std::sync::Mutex::new(Vec::new()));
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex(
            "^/api/v3/repos/a/b/contents/",
        ))
        .respond_with(TimedContents {
            delay,
            arrivals: Arc::clone(&arrivals),
        })
        .mount(&server)
        .await;
    let provider = keeping_provider(&server);
    let query: GhSearchCodeQuery = serde_json::from_value(
        json!({"owner": "a", "repo": "b", "keywords": ["alpha"], "limit": 100}),
    )
    .expect("query");
    let out = super::super::run(
        &provider,
        &query,
        Ok(&default_context()),
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
        Some(400_000),
    )
    .await
    .expect("a page");
    assert_eq!(paths_of(&out).len(), 100, "{}", out.data);
    let asked = server.received_requests().await.expect("recorded");
    let graphql = asked
        .iter()
        .filter(|request| request.url.path() == "/api/graphql")
        .count();
    let per_request = octocode_github::FILES_PER_REQUEST;
    assert!(
        graphql < 100 / per_request,
        "{graphql} GraphQL requests: not one serial request per {per_request} files"
    );
    let mut arrived = arrivals
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    arrived.sort();
    assert!(
        arrived.len() + graphql * per_request >= 100,
        "{} REST reads and {graphql} GraphQL requests cover the page",
        arrived.len()
    );
    // Reads overlap: some read starts while another is still answering.
    let overlapping = arrived
        .windows(2)
        .filter(|pair| pair[1].duration_since(pair[0]) < delay)
        .count();
    assert!(
        overlapping * 2 >= arrived.len(),
        "{overlapping} of {} REST reads start while another is in flight",
        arrived.len()
    );
}

/// A repo-scoped path that the default branch's head lists as a file is
/// read in one GraphQL request at the commit `HEAD` resolved to, as a page
/// of hits is: the folder listing that typed it at `HEAD` is the only tree
/// asked, and no REST tree or contents read at the commit follows (by REST
/// that commit's folder tree and the file's contents are two more requests).
#[tokio::test]
async fn a_file_path_is_read_in_one_graphql_request_with_no_code_search() {
    static FILES: &[(&str, &str)] = &[("src/app.rs", "fn alpha() {}\nfn beta() {}\n")];
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    crate::test_support::backed::mount_ref(&server, "HEAD").await;
    // A REST read stays answerable, so a regression shows as a request count.
    crate::test_support::backed::mount_read(&server, FILES[0].0, FILES[0].1).await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(graphql_files(FILES))
        .mount(&server)
        .await;
    let provider = keeping_provider(&server);
    let query: GhSearchCodeQuery = serde_json::from_value(
        json!({"owner": "a", "repo": "b", "keywords": ["alpha"], "path": "src/app.rs"}),
    )
    .expect("query");
    let data = execute(
        &provider,
        &query,
        &default_context(),
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
    )
    .await
    .expect("search")
    .data;
    assert_eq!(
        crate::test_support::backed::listing(&data["files"][0]),
        json!([octocode_runtime_base::response::numbered::fixture_rows(
            "1\tfn alpha() {}"
        )]),
        "{data}"
    );
    let asked = server.received_requests().await.expect("recorded");
    let count = |matches: &dyn Fn(&str) -> bool| {
        asked
            .iter()
            .filter(|request| matches(request.url.path()))
            .count()
    };
    let at_commit = format!("/git/trees/{SHA}");
    assert_eq!(
        (
            count(&|route| route == "/api/graphql"),
            count(&|route| route.contains("/git/trees/HEAD")),
            count(&|route| route.contains("/contents/") || route.contains(at_commit.as_str())),
            asked.len(),
        ),
        (1, 1, 0, 3),
        "{asked:?}"
    );
}

/// How GitHub's GraphQL answers the one file of [`file_path_search`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Graphql {
    Blob,
    Binary,
    Refused,
    Down,
}

/// Searches the file `src/app.rs` holding `body` (or a link to it, when
/// `linked`) for `alpha`: the reply, and how many requests went to GraphQL,
/// to trees at `HEAD`, and to trees and contents at the commit.
async fn file_path_search(
    body: &str,
    linked: bool,
    graphql: Graphql,
) -> (
    octocode_runtime_base::response::result::ToolData,
    [usize; 3],
) {
    use octocode_test_support::mock_http::GitRepository;
    let server = MockServer::builder().start().await;
    crate::test_support::backed::mount_ref(&server, "HEAD").await;
    let repository = if linked {
        GitRepository::new()
            .file("src/target.rs", body)
            .link("src/app.rs", "target.rs")
    } else {
        GitRepository::new().file("src/app.rs", body)
    };
    repository.mount(&server, "a", "b", SHA).await;
    let (mode, size) = if linked {
        ("120000", "target.rs".len())
    } else {
        ("100644", body.len())
    };
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/git/trees/HEAD:src"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "sha": SHA, "truncated": false,
            "tree": [{"path": "app.rs", "mode": mode, "type": "blob", "sha": oid(body), "size": size}],
        })))
        .with_priority(1)
        .mount(&server)
        .await;
    crate::test_support::backed::empty_code_search(&server, false).await;
    octocode_test_support::mock_http::mount_json(
        &server,
        "/api/v3/repos/a/b",
        200,
        json!({"default_branch": "main", "full_name": "a/b"}),
    )
    .await;
    let blob = oid(body);
    let cut = body.len() > octocode_github::BLOB_TEXT_BYTES;
    let text = (graphql != Graphql::Binary)
        .then(|| body[..body.len().min(octocode_github::BLOB_TEXT_BYTES)].to_owned());
    let size = body.len();
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(move |_: &wiremock::Request| {
            let file = json!({"oid": blob, "byteSize": size, "isBinary": graphql == Graphql::Binary,
                "isTruncated": cut, "text": text});
            let folder = json!({"entries": [{"name": "app.rs", "mode": 0o100_644, "type": "blob", "oid": blob}]});
            match graphql {
                Graphql::Down => ResponseTemplate::new(502),
                Graphql::Refused => ResponseTemplate::new(200).set_body_json(json!({
                    "data": {"r0": {"f0": null, "d0": folder}},
                    "errors": [{"type": "FORBIDDEN", "message": "denied", "path": ["r0", "f0"]}],
                })),
                Graphql::Blob | Graphql::Binary => ResponseTemplate::new(200)
                    .set_body_json(json!({"data": {"r0": {"f0": file, "d0": folder}}})),
            }
        })
        .mount(&server)
        .await;
    let query: GhSearchCodeQuery = serde_json::from_value(
        json!({"owner": "a", "repo": "b", "keywords": ["alpha"], "path": "src/app.rs"}),
    )
    .expect("query");
    let out = execute(
        &keeping_provider(&server),
        &query,
        &default_context(),
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
    )
    .await
    .expect("search");
    let asked = server.received_requests().await.expect("recorded");
    let count = |matches: &dyn Fn(&str) -> bool| {
        asked
            .iter()
            .filter(|request| matches(request.url.path()))
            .count()
    };
    let at_head = |route: &str| route.contains("/git/trees/HEAD");
    let sent = [
        count(&|route| route == "/api/graphql"),
        count(&at_head),
        count(&|route| {
            !at_head(route) && (route.contains("/git/trees/") || route.contains("/contents/"))
        }),
    ];
    (out, sent)
}

/// The size a file's folder states decides how the file is read: GraphQL
/// serves no more than [`octocode_github::BLOB_TEXT_BYTES`] of a blob, so a
/// larger one is asked of REST alone, and one past the read bound is named
/// too large from those same reads.
#[tokio::test]
async fn a_file_graphql_would_cut_is_read_by_rest_alone() {
    let of = |size: usize| {
        let hit = "fn alpha() {}\n";
        format!("{hit}{}", "x".repeat(size - hit.len()))
    };
    let limit = octocode_github::BLOB_TEXT_BYTES;
    let bound = crate::gh_search_code::lines::read_bound(&default_context())
        .budget
        .max_body_bytes;
    assert!(limit < bound, "a file can be past one and within the other");
    for (size, sent, scanned) in [
        (limit, [1, 1, 0], true),
        (limit + 1, [0, 1, 2], true),
        (bound + 1, [0, 1, 2], false),
    ] {
        let (out, asked) = file_path_search(&of(size), false, Graphql::Blob).await;
        let data = &out.data;
        assert_eq!(asked, sent, "{size}");
        assert_eq!(data["files"][0]["path"] == "src/app.rs", scanned, "{size}");
        assert_eq!(
            data["partialReasons"].to_string().contains("fileTooLarge"),
            !scanned,
            "{size}"
        );
    }
}

/// GraphQL only ever saves requests: where it vouches for no text (a binary
/// file, a link, a refusal, an outage), the reply is the one REST gives.
#[tokio::test]
async fn a_file_graphql_does_not_serve_gets_the_reply_rest_gives() {
    let text = "fn alpha() {}\n";
    let (served, _) = file_path_search(text, false, Graphql::Blob).await;
    for graphql in [Graphql::Refused, Graphql::Down] {
        let (out, _) = file_path_search(text, false, graphql).await;
        assert_eq!(out.data, served.data, "{graphql:?}");
    }
    let binary = "alpha\0\u{1}\n";
    let (by_rest, _) = file_path_search(binary, false, Graphql::Down).await;
    let (out, _) = file_path_search(binary, false, Graphql::Binary).await;
    assert_eq!(out.data, by_rest.data);
    let (by_rest, _) = file_path_search(text, true, Graphql::Down).await;
    let (out, _) = file_path_search(text, true, Graphql::Blob).await;
    assert_eq!(out.data, by_rest.data);
}

#[tokio::test]
async fn pinned_probe_authentication_refusal_stops_before_rest_reads() {
    let server = MockServer::builder().start().await;
    mount_hit(&server, "alpha", SHA).await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({"message":"Bad credentials"})),
        )
        .mount(&server)
        .await;
    let query = serde_json::from_value(json!({"owner":"a","repo":"b","keywords":["alpha"]}))
        .expect("query");
    let result = execute(
        &keeping_provider(&server),
        &query,
        &default_context(),
        &Passthrough,
        &|_| false,
    )
    .await;
    let Err(error) = result else {
        panic!("authentication refusal must propagate")
    };
    assert_eq!(
        error.kind,
        octocode_github::ProviderErrorKind::Authentication
    );
    let calls = server.received_requests().await.expect("requests");
    assert_eq!(calls.len(), 2, "only search and GraphQL: {calls:?}");
}
