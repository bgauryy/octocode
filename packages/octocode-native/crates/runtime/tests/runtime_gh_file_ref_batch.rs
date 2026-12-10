//! A ghGetFileContent batch resolves each repository ref once, and reads
//! only the files: when a file last changed is its history, one documented
//! call away (ghSearchHistory), never a request or a lead of the read.

use crate::support::{Workspace, call, github_api};
use serde_json::{Value, json};
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

/// Refs of `owner/repo` resolve to [`SHA`] and its files read as raw text.
async fn server(owner: &str, repo: &str) -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path_regex(format!(
            "^/api/v3/repos/{owner}/{repo}/commits/[^/]+$"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_string(SHA))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(format!(
            "^/api/v3/repos/{owner}/{repo}/contents/.+$"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            b"hello\n".as_slice(),
            "application/vnd.github.raw; charset=utf-8",
        ))
        .mount(&server)
        .await;
    server
}

async fn read_batch(server: &MockServer, owner: &str, repo: &str, files: &[&str]) -> Value {
    // GitHub's tree of the commit lists each file: the symlink check a read asks first.
    for file in files {
        octocode_test_support::mock_http::list_in_trees(server, owner, repo, file).await;
    }
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&github_api(server));
    let queries = files
        .iter()
        .map(|file| json!({"owner":owner,"repo":repo,"path":file}))
        .collect::<Vec<_>>();
    let outcome = call(&runtime, "ghGetFileContent", json!({"queries":queries}))
        .await
        .expect("batch");
    runtime.close().await;
    outcome.structured_content.into_value()
}

/// Three rows at one ref: one resolution, one GraphQL read of the three files
/// together (TE6; this server answers no GraphQL, so each file is then read by
/// REST as before), then the three contents reads and nothing else. No row
/// states its file's last change or leads to it.
#[tokio::test]
async fn three_rows_resolve_their_ref_once_and_ask_only_for_their_files() {
    let server = server("a", "b").await;
    let files = ["a.txt", "b.txt", "c.txt"];
    let out = read_batch(&server, "a", "b", &files).await;
    let requests = server.received_requests().await.unwrap();
    let paths = requests
        .iter()
        .map(|request| request.url.path().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        paths
            .iter()
            .filter(|path| path.starts_with("/api/v3/repos/a/b/commits/"))
            .count(),
        1,
        "{paths:?}"
    );
    assert_eq!(
        paths
            .iter()
            .filter(|path| path.contains("/contents/"))
            .count(),
        3,
        "{paths:?}"
    );
    // The batch's one read of its files together.
    assert_eq!(
        paths.iter().filter(|path| *path == "/api/graphql").count(),
        1,
        "{paths:?}"
    );
    // The tree read that says a path is no link is no last-commit request.
    let asked = paths
        .iter()
        .filter(|path| !path.contains("/git/trees/") && *path != "/api/graphql")
        .count();
    assert_eq!(asked, 4, "no last-commit request: {paths:?}");
    for (index, file) in files.iter().enumerate() {
        let data = &out["results"][index]["data"];
        assert!(data.get("modifiedAt").is_none(), "{out}");
        assert!(data.get("lastModifiedBy").is_none(), "{out}");
        assert!(
            data["related"]
                .as_array()
                .into_iter()
                .flatten()
                .all(|lead| lead["tool"] != "ghSearchHistory"),
            "{file}: {out}"
        );
    }
}

/// The resolution keeps the spelling of the row's repository, and a
/// withheld path asks GitHub nothing.
#[tokio::test]
async fn the_resolution_keeps_the_rows_spelling_and_withheld_paths_send_nothing() {
    let server = server("Ab", "Cd").await;
    let out = read_batch(&server, "Ab", "Cd", &["a.txt", ".env", "b.txt"]).await;
    let requests = server.received_requests().await.unwrap();
    assert!(
        requests
            .iter()
            .all(|request| !request.url.path().contains(".env")),
        "{requests:?}"
    );
    // Nor does the batch's GraphQL read of its files name it.
    assert!(
        requests
            .iter()
            .all(|request| !String::from_utf8_lossy(&request.body).contains(".env")),
        "{requests:?}"
    );
    assert_eq!(
        requests
            .iter()
            .filter(|request| request
                .url
                .path()
                .starts_with("/api/v3/repos/Ab/Cd/commits/"))
            .count(),
        1,
        "{out}"
    );
    assert_eq!(
        out["results"][0]["data"]["content"],
        octocode_runtime_base::response::numbered::fixture_rows("1\thello\n"),
        "{out}"
    );
}

/// `count` numbered lines of the file `name`.
fn lines(name: &str, count: usize) -> String {
    (1..=count)
        .map(|line| format!("{name} line {line:04} of the source\n"))
        .collect()
}

/// Refs of `a/b` resolve to [`SHA`]; each of `files` reads as its raw text.
async fn files_server(files: &[(&str, String)]) -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path_regex("^/api/v3/repos/a/b/commits/[^/]+$"))
        .respond_with(ResponseTemplate::new(200).set_body_string(SHA))
        .mount(&server)
        .await;
    for (file, body) in files {
        Mock::given(method("GET"))
            .and(wiremock::matchers::path(format!(
                "/api/v3/repos/a/b/contents/{file}"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                body.clone().into_bytes(),
                "application/vnd.github.raw; charset=utf-8",
            ))
            .mount(&server)
            .await;
        octocode_test_support::mock_http::list_in_trees(&server, "a", "b", file).await;
    }
    server
}

/// Requests `server` received whose path holds `part`.
async fn sent(server: &MockServer, part: &str) -> usize {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path().contains(part))
        .count()
}

/// The source text of a row's content, its line gutter stripped.
fn text(data: &Value) -> String {
    data["content"]
        .as_str()
        .unwrap_or_default()
        .split_inclusive('\n')
        .map(|line| {
            octocode_runtime_base::response::numbered::numbered_row(line)
                .map_or(line, |row| row.text)
        })
        .collect()
}

/// GR3: a GitHub file read fills its batch's page like water. A row that
/// finishes under its equal share leaves the rest to the row still
/// reading, which is read again with the wider share and finishes in the
/// same page; the re-read sends GitHub nothing (its body is the answer
/// pinned to the resolved commit, its ref the batch's resolution).
#[tokio::test]
async fn a_wider_reread_fills_the_page_and_sends_nothing() {
    let small = lines("small", 2);
    let big = lines("big", 90);
    let server = files_server(&[("small.txt", small.clone()), ("big.txt", big.clone())]).await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&github_api(&server));
    let input = json!({"responseChars": 5000, "queries": [
        {"owner": "a", "repo": "b", "path": "small.txt"},
        {"owner": "a", "repo": "b", "path": "big.txt"},
    ]});
    let out = call(&runtime, "ghGetFileContent", input)
        .await
        .expect("batch")
        .structured_content
        .into_value();
    runtime.close().await;
    let half = (5000 - 2 * "{\"index\":0,\"data\":{}}".len()) / 2;
    assert!(
        serde_json::to_string(&out["results"][1]["data"])
            .expect("row")
            .encode_utf16()
            .count()
            > half,
        "the big row outgrows an equal share: {out}"
    );
    assert_eq!(text(&out["results"][0]["data"]), small, "{out}");
    assert_eq!(text(&out["results"][1]["data"]), big, "{out}");
    assert!(
        out["results"][1]["data"]
            .pointer("/next/nextPage")
            .is_none(),
        "{out}"
    );
    assert!(out.pointer("/next").is_none(), "{out}");
    // Each file's body was asked for once: the wider re-read sent nothing.
    assert_eq!(sent(&server, "/contents/small.txt").await, 1);
    assert_eq!(sent(&server, "/contents/big.txt").await, 1);
    assert_eq!(sent(&server, "/commits/").await, 1);
}

/// GR3: GitHub file rows that both read on continue together, in one
/// call: no row keeps a walk of its own, and walking that one call reads
/// each file whole, once, with no body asked twice.
#[tokio::test]
async fn rows_still_reading_continue_together_in_one_call() {
    let sources = [
        ("one.txt", lines("one", 400)),
        ("two.txt", lines("two", 400)),
    ];
    let server = files_server(&sources).await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&github_api(&server));
    let queries = sources
        .iter()
        .map(|(file, _)| json!({"owner": "a", "repo": "b", "path": file}))
        .collect::<Vec<_>>();
    let mut input = json!({"responseChars": 6000, "queries": queries});
    let mut read = vec![String::new(); sources.len()];
    let mut calls = 0;
    loop {
        calls += 1;
        assert!(calls <= 100, "the walk ends");
        let page = call(&runtime, "ghGetFileContent", input)
            .await
            .expect("page")
            .structured_content
            .into_value();
        let rows = page["results"].as_array().expect("rows");
        for row in rows {
            assert!(
                row["data"].pointer("/next/nextPage").is_none(),
                "one call continues both: {page}"
            );
            let index = row["index"].as_u64().expect("index") as usize;
            read[index].push_str(&text(&row["data"]));
        }
        match page.pointer("/next/input") {
            Some(next) => input = next.clone(),
            None => break,
        }
    }
    runtime.close().await;
    assert!(calls > 1, "both files outgrow one page");
    for ((file, source), read) in sources.iter().zip(&read) {
        assert_eq!(read, source, "{file} read whole, once");
        assert_eq!(
            sent(&server, &format!("/contents/{file}")).await,
            1,
            "{file}"
        );
    }
}

/// GR7: a repository named as its clone URL names it (`b.git`) that GitHub
/// does not resolve: the failure row's first related[] request is the same
/// read naming `b`, valid against the ghGetFileContent output contract
/// (`call` checks it).
#[tokio::test]
async fn a_clone_suffix_repository_leads_to_the_bare_name_read() {
    let server = MockServer::builder().start().await;
    // The owner's login exists: only the repository is missing.
    Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/api/v3/users/a"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"login": "a"})))
        .mount(&server)
        .await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"message": "Not Found"})))
        .mount(&server)
        .await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&github_api(&server));
    let out = call(
        &runtime,
        "ghGetFileContent",
        json!({"owner": "a", "repo": "b.git", "path": "README.md", "ref": SHA}),
    )
    .await
    .expect("failure row")
    .structured_content
    .into_value();
    runtime.close().await;
    let data = &out["results"][0]["data"];
    assert!(data["errorCode"].is_string(), "{out}");
    assert_ne!(data["errorCode"], "outputContractViolation", "{out}");
    let first = &data["related"][0];
    assert_eq!(first["tool"], "ghGetFileContent", "{out}");
    assert_eq!(first["input"]["queries"][0]["repo"], "b", "{out}");
    assert_eq!(first["input"]["queries"][0]["path"], "README.md", "{out}");
}

/// GraphQL's answer for the one file `path` of `a/b` at [`SHA`]: `blob` for
/// the file's object and, for its folder's, a tree listing it as a regular
/// file whose object is that blob. Read at a ref (`c0`), the ref names
/// commit `head`, whose tree holds the same file.
struct OneFile {
    path: &'static str,
    blob: Value,
    head: &'static str,
}

impl wiremock::Respond for OneFile {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
        let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
        let (dir, name) = self.path.rsplit_once('/').unwrap_or(("", self.path));
        let entries =
            json!([{"name": name, "mode": 0o100_644, "type": "blob", "oid": self.blob["oid"]}]);
        let variables = body["variables"].as_object().cloned().unwrap_or_default();
        if variables.contains_key("c0") {
            let mut commit = serde_json::Map::new();
            commit.insert("oid".into(), json!(self.head));
            for (alias, at) in &variables {
                let Some(at) = at.as_str() else { continue };
                if alias.starts_with('f') && at == self.path {
                    commit.insert(alias.clone(), json!({"object": self.blob}));
                } else if alias.starts_with('d') && at == dir {
                    commit.insert(alias.clone(), json!({"object": {"entries": entries}}));
                }
            }
            return ResponseTemplate::new(200)
                .set_body_json(json!({"data": {"r0": {"c0": commit}}}));
        }
        let mut objects = serde_json::Map::new();
        for (alias, expression) in &variables {
            let Some(expression) = expression.as_str() else {
                continue;
            };
            if expression == format!("{SHA}:{}", self.path) {
                objects.insert(alias.clone(), self.blob.clone());
            } else if dir.is_empty() && expression == SHA {
                objects.insert(alias.clone(), json!({"tree": {"entries": entries}}));
            } else if expression == format!("{SHA}:{dir}") {
                objects.insert(alias.clone(), json!({"entries": entries}));
            }
        }
        ResponseTemplate::new(200).set_body_json(json!({"data": {"r0": objects}}))
    }
}

/// `a/b` resolving its refs to [`SHA`], whose file `path` holds `bytes`
/// (REST raw and tree reads), with GraphQL answering `blob` for it.
async fn one_file_server(path: &'static str, bytes: &[u8], blob: Value) -> MockServer {
    one_file_server_at(path, bytes, blob, SHA).await
}

/// [`one_file_server`] whose GraphQL reads a ref at commit `head`.
async fn one_file_server_at(
    path: &'static str,
    bytes: &[u8],
    blob: Value,
    head: &'static str,
) -> MockServer {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path_regex("^/api/v3/repos/a/b/commits/[^/]+$"))
        .respond_with(ResponseTemplate::new(200).set_body_string(SHA))
        .mount(&server)
        .await;
    // The server holds this one file: every contents read is of it.
    Mock::given(method("GET"))
        .and(path_regex("^/api/v3/repos/a/b/contents/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(bytes.to_vec(), "application/vnd.github.raw; charset=utf-8"),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(wiremock::matchers::path("/api/graphql"))
        .respond_with(OneFile { path, blob, head })
        .mount(&server)
        .await;
    octocode_test_support::mock_http::list_in_trees(&server, "a", "b", path).await;
    server
}

/// The one read of `query` on `server`, its reply.
async fn read_one(server: &MockServer, query: Value) -> Value {
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&github_api(server));
    let outcome = call(&runtime, "ghGetFileContent", json!({"queries": [query]}))
        .await
        .expect("read");
    runtime.close().await;
    outcome.structured_content.into_value()
}

/// One text file of one ref is one GraphQL request beside the ref's
/// resolution: its folder's tree (the symlink check) and its blob come back
/// together, so no REST tree or contents read is sent. At a commit SHA,
/// nothing is resolved and the GraphQL request is the only one.
#[tokio::test]
async fn one_text_file_is_one_graphql_read_and_no_rest_read_of_it() {
    // `git hash-object` of "hello\n".
    let blob = json!({"oid": "ce013625030ba8dba906f756967f9e9ca394464a", "byteSize": 6,
        "isBinary": false, "isTruncated": false, "text": "hello\n"});
    for (reference, resolutions) in [(None, 1), (Some(SHA), 0)] {
        let server = one_file_server("src/a.txt", b"hello\n", blob.clone()).await;
        let mut query = json!({"owner": "a", "repo": "b", "path": "src/a.txt"});
        if let Some(reference) = reference {
            query["ref"] = json!(reference);
        }
        let out = read_one(&server, query).await;
        assert_eq!(
            out["results"][0]["data"]["content"],
            octocode_runtime_base::response::numbered::fixture_rows("1\thello\n"),
            "{out}"
        );
        assert_eq!(sent(&server, "/api/graphql").await, 1, "{reference:?}");
        assert_eq!(sent(&server, "/contents/").await, 0, "{reference:?}");
        assert_eq!(sent(&server, "/git/trees/").await, 0, "{reference:?}");
        assert_eq!(
            sent(&server, "/commits/").await,
            resolutions,
            "{reference:?}"
        );
    }
}

/// A file GraphQL cannot vouch for (here a binary blob, which it answers
/// without text) is read by REST: only its contents read, since the folder's
/// tree in the same GraphQL answer already showed the path a regular file
/// with no symlink on it.
#[tokio::test]
async fn one_binary_file_falls_back_to_its_rest_contents_read_alone() {
    let bytes = b"\x00\x01bin\x00";
    // `git hash-object` of `bytes`.
    let blob = json!({"oid": "6d1658527afa9659dcc9de3aec9dcba7c0c693ee", "byteSize": bytes.len(),
        "isBinary": true, "isTruncated": false, "text": null});
    let server = one_file_server("img/a.bin", bytes, blob).await;
    let out = read_one(
        &server,
        json!({"owner": "a", "repo": "b", "path": "img/a.bin", "ref": SHA}),
    )
    .await;
    assert!(out["results"][0]["data"].is_object(), "{out}");
    assert_eq!(sent(&server, "/api/graphql").await, 1, "{out}");
    assert_eq!(sent(&server, "/contents/").await, 1, "{out}");
    assert_eq!(sent(&server, "/git/trees/").await, 0, "{out}");
}

/// The GraphQL request bodies `server` received.
async fn graphql_bodies(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() == "/api/graphql")
        .map(|request| serde_json::from_slice(&request.body).unwrap_or_default())
        .collect()
}

/// A file read at a ref (here the default branch) is read beside the ref's
/// resolution, not after it: its one GraphQL request names the ref, never
/// the commit the resolution answers, so it waits on nothing; the read then
/// sends nothing else.
#[tokio::test]
async fn a_file_at_a_ref_is_read_beside_the_refs_resolution() {
    // `git hash-object` of "hello\n".
    let blob = json!({"oid": "ce013625030ba8dba906f756967f9e9ca394464a", "byteSize": 6,
        "isBinary": false, "isTruncated": false, "text": "hello\n"});
    let server = one_file_server("src/a.txt", b"hello\n", blob).await;
    let out = read_one(
        &server,
        json!({"owner": "a", "repo": "b", "path": "src/a.txt"}),
    )
    .await;
    assert_eq!(
        out["results"][0]["data"]["content"],
        octocode_runtime_base::response::numbered::fixture_rows("1\thello\n"),
        "{out}"
    );
    let bodies = graphql_bodies(&server).await;
    assert_eq!(bodies.len(), 1, "{bodies:?}");
    assert_eq!(bodies[0]["variables"]["c0"], "HEAD", "{}", bodies[0]);
    assert!(!bodies[0].to_string().contains(SHA), "{}", bodies[0]);
    assert_eq!(sent(&server, "/commits/").await, 1, "{out}");
    assert_eq!(sent(&server, "/contents/").await, 0, "{out}");
    assert_eq!(sent(&server, "/git/trees/").await, 0, "{out}");
}

/// A ref that moved between its resolution and the read beside it: what the
/// read found belongs to the other commit, so the file is read at the
/// commit the resolution answered, as before, and states its bytes there.
#[tokio::test]
async fn a_ref_that_moved_reads_the_file_at_the_resolved_commit() {
    const MOVED: &str = "fedcba9876543210fedcba9876543210fedcba98";
    let blob = json!({"oid": "ce013625030ba8dba906f756967f9e9ca394464a", "byteSize": 6,
        "isBinary": false, "isTruncated": false, "text": "hello\n"});
    let server = one_file_server_at("src/a.txt", b"hello\n", blob, MOVED).await;
    let out = read_one(
        &server,
        json!({"owner": "a", "repo": "b", "path": "src/a.txt"}),
    )
    .await;
    assert_eq!(
        out["results"][0]["data"]["content"],
        octocode_runtime_base::response::numbered::fixture_rows("1\thello\n"),
        "{out}"
    );
    assert!(out.to_string().contains(SHA), "{out}");
    assert!(!out.to_string().contains(MOVED), "{out}");
    let bodies = graphql_bodies(&server).await;
    assert_eq!(bodies.len(), 2, "the ref, then the commit: {bodies:?}");
    assert!(bodies[1].to_string().contains(SHA), "{}", bodies[1]);
    assert_eq!(sent(&server, "/contents/").await, 0, "{out}");
}
