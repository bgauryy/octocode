//! A commit's files read many to a GraphQL request: each file the answer
//! vouches for is then read with nothing sent, and every file it cannot vouch
//! for (a link, a binary, a cut or altered text, an alias error) is read by
//! REST as before, from the same bytes GitHub serves there.
use super::links::keeping_provider;
use super::*;
use octocode_test_support::mock_http::GitRepository;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use wiremock::{Request, Respond};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// The git object id of a blob holding `text`.
fn oid(text: &str) -> String {
    use sha1::Digest as _;
    let mut digest = sha1::Sha1::new();
    digest.update(format!("blob {}\0", text.len()).as_bytes());
    digest.update(text.as_bytes());
    hex::encode(digest.finalize())
}

/// GraphQL's view of one repository at [`COMMIT`]: each file's tree entry
/// (`mode`, `type`, `oid`) and blob `object` as GitHub answers `Commit.file`.
#[derive(Clone, Default)]
struct Answers {
    /// Path → (git mode, entry type, entry oid, blob answer).
    files: BTreeMap<String, (u32, &'static str, String, Value)>,
    /// Aliases answered with an error naming them.
    failing: Vec<String>,
    /// Symlinked parent directories: `Commit.file(path:)` through them answers `null`.
    symlinked_dirs: Vec<String>,
}

impl Answers {
    fn file(mut self, path: &str, text: &str) -> Self {
        let digest = oid(text);
        self.files.insert(
            path.to_owned(),
            (
                0o100_644,
                "blob",
                digest.clone(),
                json!({"oid": digest, "byteSize": text.len(), "isBinary": false, "isTruncated": false, "text": text}),
            ),
        );
        self
    }

    fn altered(mut self, path: &str, change: impl FnOnce(&mut Value)) -> Self {
        change(&mut self.files.get_mut(path).expect("file").3);
        self
    }

    fn mode(mut self, path: &str, mode: u32) -> Self {
        self.files.get_mut(path).expect("file").0 = mode;
        self
    }

    fn entry_kind(mut self, path: &str, kind: &'static str) -> Self {
        self.files.get_mut(path).expect("file").1 = kind;
        self
    }
}

/// The substring of `query` belonging to `r{group}: repository(...) { ... }`.
fn repository_selection<'q>(query: &'q str, group: &str) -> Option<&'q str> {
    let marker = format!("r{group}:");
    let start = query.find(&marker)?;
    let rest = &query[start..];
    let open = rest.find('{')?;
    let mut depth = 0usize;
    for (offset, ch) in rest[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&rest[..=open + offset]);
                }
            }
            _ => {}
        }
    }
    None
}

/// GraphQL for several repositories: `(owner, commit, answers)` each, the
/// group of a document's `r{g}` alias found by its owner variable `o{g}`.
struct Repositories(Vec<(&'static str, &'static str, Answers)>);

impl Answers {
    /// The commit object `c{g}` names: `commit_oid`, each file read through
    /// `Commit.file(path:)` with `mode`, `type`, `oid`, and `object`.
    fn commit_entries(
        &self,
        commit_oid: &str,
        selection: &str,
        variables: &serde_json::Map<String, Value>,
        errors: &mut Vec<Value>,
        repository: &str,
    ) -> Value {
        let group = repository.trim_start_matches('r');
        let mut commit = serde_json::Map::new();
        commit.insert("oid".into(), json!(commit_oid));
        for (alias, at) in variables {
            let Some(at) = at.as_str() else { continue };
            if !alias.starts_with('f') || !selection.contains(&format!(" {alias}: file(")) {
                continue;
            }
            if self.failing.contains(alias) {
                commit.insert(alias.clone(), Value::Null);
                errors.push(
                    json!({"message": "denied", "path": [repository, format!("c{group}"), alias]}),
                );
                continue;
            }
            if self
                .symlinked_dirs
                .iter()
                .any(|dir| at.starts_with(&format!("{dir}/")))
            {
                commit.insert(alias.clone(), Value::Null);
                continue;
            }
            let Some((mode, kind, entry_oid, object)) = self.files.get(at) else {
                commit.insert(alias.clone(), Value::Null);
                errors.push(json!({
                    "type": "NOT_FOUND",
                    "path": [repository, format!("c{group}"), alias],
                    "message": format!("Could not resolve file for path '{at}'."),
                }));
                continue;
            };
            commit.insert(
                alias.clone(),
                json!({
                    "mode": mode,
                    "type": kind,
                    "oid": entry_oid,
                    "object": object,
                }),
            );
        }
        Value::Object(commit)
    }
}

impl Respond for Repositories {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let body: Value = serde_json::from_slice(&request.body).expect("graphql body");
        let query = body["query"].as_str().expect("graphql query");
        assert!(
            !query.contains("entries"),
            "batch document must not list folder trees: {query}"
        );
        let variables = body["variables"].as_object().expect("variables");
        assert!(
            variables.keys().all(|k| !k.starts_with('d')),
            "batch variables must not carry folder aliases: {variables:?}"
        );
        let mut data = serde_json::Map::new();
        let mut errors = Vec::new();
        for (name, owner) in variables {
            let Some(group) = name.strip_prefix('o') else {
                continue;
            };
            let Some((_, commit, answers)) = self.0.iter().find(|(known, ..)| owner == known)
            else {
                continue;
            };
            let alias = format!("r{group}");
            let Some(selection) = repository_selection(query, group) else {
                continue;
            };
            let expression = variables
                .get(&format!("c{group}"))
                .and_then(Value::as_str)
                .expect("commit expression variable c{group}");
            let resolved = if expression.len() == 40
                && expression.bytes().all(|b| b.is_ascii_hexdigit())
                && !expression.eq_ignore_ascii_case(commit)
            {
                Value::Null
            } else {
                answers.commit_entries(commit, selection, variables, &mut errors, &alias)
            };
            data.insert(alias, json!({ format!("c{group}"): resolved }));
        }
        ResponseTemplate::new(200).set_body_json(json!({"data": data, "errors": errors}))
    }
}

async fn mount(server: &MockServer, answers: Answers, rest: GitRepository) {
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(Repositories(vec![("a", COMMIT, answers)]))
        .mount(server)
        .await;
    rest.mount(server, "a", "b", COMMIT).await;
}

fn context() -> RequestContext {
    with_token("secret", Duration::from_secs(5), 1 << 20)
}

fn at(path: &str) -> ContentRequest {
    ContentRequest {
        owner: "a".into(),
        repo: "b".into(),
        path: path.into(),
        reference: Some(COMMIT.into()),
    }
}

async fn read(provider: &GitHubProvider, path: &str, context: &RequestContext) -> Vec<u8> {
    provider
        .get_file_bytes_following_links(&at(path), context, &|_: &str| false)
        .await
        .expect("read")
        .expect("not withheld")
        .0
        .bytes
        .to_vec()
}

/// Requests other than GraphQL's.
async fn rest_requests(server: &MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() != "/api/graphql")
        .count()
}

async fn graphql_requests(server: &MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() == "/api/graphql")
        .count()
}

fn paths(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// Reads `files` of `a/b` at [`COMMIT`] ahead, as a search page does.
async fn warm(provider: &GitHubProvider, files: &[String], context: &RequestContext) {
    let group = crate::FilesAtCommit {
        owner: "a",
        repo: "b",
        commit: COMMIT,
        paths: files,
    };
    provider.warm_files_at_commits(&[group], context).await;
}

#[tokio::test]
async fn a_commits_files_are_read_in_one_request_and_then_read_with_nothing_sent() {
    let server = MockServer::start().await;
    let files = [
        ("src/a.rs", "fn a() {}\n"),
        ("src/b.rs", "fn b() {}\r\n"),
        ("README.md", "# α\n"),
    ];
    let mut answers = Answers::default();
    let mut rest = GitRepository::new();
    for (path, text) in files {
        answers = answers.file(path, text);
        rest = rest.file(path, text);
    }
    mount(&server, answers, rest).await;
    let (provider, held) = keeping_provider(&server).await;
    let context = context();
    let names = files.map(|(path, _)| path);
    warm(&provider, &paths(&names), &context).await;
    assert_eq!(graphql_requests(&server).await, 1);
    assert_eq!(
        held.hits.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "warming must not probe its own writes"
    );
    for (path, text) in files {
        assert_eq!(read(&provider, path, &context).await, text.as_bytes());
        // A read that refuses links reads the same proof.
        let bytes = provider
            .get_file_bytes(&at(path), &context)
            .await
            .expect("read")
            .bytes;
        assert_eq!(bytes.as_ref(), text.as_bytes());
    }
    assert_eq!(
        rest_requests(&server).await,
        0,
        "every read was vouched for"
    );
    // Asked again, nothing is sent: the files already answer.
    warm(&provider, &paths(&names), &context).await;
    assert_eq!(graphql_requests(&server).await, 1);
}

/// What another process's earlier read leaves visible mid-write: a file's
/// body kept, its link proof not yet. The warm-up must not call such a file
/// answered, or its read asks REST for the folder's tree: whether it does
/// would depend on when the other writer finished.
#[tokio::test]
async fn a_body_kept_without_its_link_proof_is_still_warmed() {
    let server = MockServer::start().await;
    let (path, text) = ("src/a.rs", "fn a() {}\n");
    mount(
        &server,
        Answers::default().file(path, text),
        GitRepository::new().file(path, text),
    )
    .await;
    let (provider, held) = keeping_provider(&server).await;
    let context = context();
    let files = paths(&[path]);
    warm(&provider, &files, &context).await;
    assert_eq!(graphql_requests(&server).await, 1);
    let blob = oid(text);
    held.answers
        .lock()
        .unwrap()
        .retain(|_, saved| saved.answer.body.as_str() != blob);
    assert!(
        held.answers.lock().unwrap().values().any(|saved| saved
            .answer
            .body
            .as_str()
            .contains(text)),
        "the body stays kept"
    );
    warm(&provider, &files, &context).await;
    assert_eq!(
        graphql_requests(&server).await,
        2,
        "a file without its proof is read ahead again"
    );
    assert_eq!(read(&provider, path, &context).await, text.as_bytes());
    assert_eq!(rest_requests(&server).await, 0, "the proof was kept");
}

/// One way GitHub's answer cannot vouch for a file: its name and the change
/// to the answer.
type Case = (&'static str, Box<dyn Fn(Answers) -> Answers>);

#[tokio::test]
async fn a_file_the_answer_cannot_vouch_for_is_read_by_rest() {
    let text = "caf\u{20ac}\n";
    // GitHub's text with a character replaced: the same byteSize, other bytes.
    let lossy = "caf\u{fffd}\n";
    assert_eq!(lossy.len(), text.len());
    let cases: [Case; 7] = [
        (
            "a lossy text of the same byteSize",
            Box::new(move |answers| {
                answers.altered("src/x.rs", |blob| blob["text"] = json!(lossy))
            }),
        ),
        (
            "a cut text",
            Box::new(|answers| {
                answers.altered("src/x.rs", |blob| blob["isTruncated"] = json!(true))
            }),
        ),
        (
            "a binary blob",
            Box::new(|answers| {
                answers.altered("src/x.rs", |blob| {
                    blob["isBinary"] = json!(true);
                    blob["text"] = Value::Null;
                })
            }),
        ),
        (
            "a symlink entry",
            Box::new(|answers| answers.mode("src/x.rs", 0o120_000)),
        ),
        (
            "a non-blob entry",
            Box::new(|answers| answers.entry_kind("src/x.rs", "commit")),
        ),
        (
            "a blob that is not the tree's entry",
            Box::new(|answers| {
                answers.altered("src/x.rs", |blob| blob["oid"] = json!("e".repeat(40)))
            }),
        ),
        (
            "an error naming the file's alias",
            Box::new(|mut answers| {
                answers.failing.push("f0".to_owned());
                answers
            }),
        ),
    ];
    for (case, alter) in cases {
        let server = MockServer::start().await;
        let answers = alter(
            Answers::default()
                .file("src/x.rs", text)
                .file("src/y.rs", "y\n"),
        );
        let rest = GitRepository::new()
            .file("src/x.rs", text)
            .file("src/y.rs", "y\n");
        mount(&server, answers, rest).await;
        let (provider, _) = keeping_provider(&server).await;
        let context = context();
        warm(&provider, &paths(&["src/x.rs", "src/y.rs"]), &context).await;
        assert_eq!(
            read(&provider, "src/x.rs", &context).await,
            text.as_bytes(),
            "{case}"
        );
        assert!(
            rest_requests(&server).await > 0,
            "{case}: x is read by REST"
        );
        let before = rest_requests(&server).await;
        assert_eq!(
            read(&provider, "src/y.rs", &context).await,
            b"y\n",
            "{case}"
        );
        assert_eq!(
            rest_requests(&server).await,
            before,
            "{case}: y stays vouched for"
        );
    }
}

#[tokio::test]
async fn a_symlinked_parent_folder_answers_null_and_vouches_for_none_of_its_files() {
    let server = MockServer::start().await;
    let mut answers = Answers::default()
        .file("docs/a.md", "a\n")
        .file("bin/run.sh", "#!/bin/sh\n")
        .mode("bin/run.sh", 0o100_755);
    // `Commit.file(path:)` resolves through real directories only and answers
    // `null` when any parent segment is a symlink.
    answers.symlinked_dirs.push("docs".to_owned());
    mount(
        &server,
        answers,
        GitRepository::new()
            .file("docs/a.md", "a\n")
            .file("bin/run.sh", "#!/bin/sh\n"),
    )
    .await;
    let (provider, _) = keeping_provider(&server).await;
    let context = context();
    warm(&provider, &paths(&["docs/a.md", "bin/run.sh"]), &context).await;
    // Executable regular file (0o100_755) is vouched for with zero REST reads.
    assert_eq!(
        read(&provider, "bin/run.sh", &context).await,
        b"#!/bin/sh\n"
    );
    assert_eq!(rest_requests(&server).await, 0);
    assert_eq!(read(&provider, "docs/a.md", &context).await, b"a\n");
    assert!(rest_requests(&server).await > 0);
}

#[tokio::test]
async fn without_a_credential_nothing_is_asked_of_graphql() {
    let server = MockServer::start().await;
    mount(
        &server,
        Answers::default().file("a.rs", "a\n"),
        GitRepository::new().file("a.rs", "a\n"),
    )
    .await;
    let (provider, _) = keeping_provider(&server).await;
    let anonymous = RequestContext::with_timeout(Duration::from_secs(5), 1 << 20);
    warm(&provider, &paths(&["a.rs"]), &anonymous).await;
    assert_eq!(graphql_requests(&server).await, 0);
}

/// Files of two repositories share one request: each answered under its
/// repository's alias, each kept for its own repository's reads.
#[tokio::test]
async fn files_of_two_repositories_are_read_in_one_request() {
    const OTHER: &str = "89abcdef0123456789abcdef0123456789abcdef";
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(Repositories(vec![
            ("a", COMMIT, Answers::default().file("x.rs", "x\n")),
            ("c", OTHER, Answers::default().file("src/y.rs", "y\n")),
        ]))
        .mount(&server)
        .await;
    let (provider, _) = keeping_provider(&server).await;
    let context = context();
    let (x, y) = (paths(&["x.rs"]), paths(&["src/y.rs"]));
    let groups = [
        crate::FilesAtCommit {
            owner: "a",
            repo: "b",
            commit: COMMIT,
            paths: &x,
        },
        crate::FilesAtCommit {
            owner: "c",
            repo: "d",
            commit: OTHER,
            paths: &y,
        },
    ];
    provider.warm_files_at_commits(&groups, &context).await;
    assert_eq!(graphql_requests(&server).await, 1);
    assert_eq!(read(&provider, "x.rs", &context).await, b"x\n");
    let other = ContentRequest {
        owner: "c".into(),
        repo: "d".into(),
        path: "src/y.rs".into(),
        reference: Some(OTHER.into()),
    };
    let bytes = provider
        .get_file_bytes(&other, &context)
        .await
        .expect("read")
        .bytes;
    assert_eq!(bytes.as_ref(), b"y\n");
    assert_eq!(rest_requests(&server).await, 0);
}

/// Two refs in the same call can resolve to the same commit. Duplicates
/// should neither push the unique files into another chunk nor cause extra
/// cache probes when already answered.
#[tokio::test]
async fn equivalent_pins_share_the_commit_and_file_aliases_before_chunking() {
    let server = MockServer::start().await;
    let files: Vec<_> = (0..crate::FILES_PER_REQUEST)
        .map(|i| format!("src/file{i}.rs"))
        .collect();
    let mut answers = Answers::default();
    for name in &files {
        answers = answers.file(name, name);
    }
    mount(&server, answers, GitRepository::new()).await;
    let (provider, held) = keeping_provider(&server).await;
    let context = context();
    let upper = COMMIT.to_ascii_uppercase();
    let groups = [
        crate::FilesAtCommit {
            owner: "a",
            repo: "b",
            commit: &upper,
            paths: &files[..1],
        },
        crate::FilesAtCommit {
            owner: "a",
            repo: "b",
            commit: COMMIT,
            paths: &files,
        },
    ];
    provider.warm_files_at_commits(&groups, &context).await;
    assert_eq!(graphql_requests(&server).await, 1);
    let requests = server.received_requests().await.expect("requests");
    let body: Value = serde_json::from_slice(&requests[0].body).expect("GraphQL");
    let variables = body["variables"].as_object().expect("variables");
    assert_eq!(variables.keys().filter(|k| k.starts_with('d')).count(), 0);
    assert_eq!(variables.keys().filter(|k| k.starts_with('c')).count(), 1);
    assert_eq!(
        variables.keys().filter(|k| k.starts_with('f')).count(),
        files.len()
    );
    let hits = || held.hits.load(std::sync::atomic::Ordering::Relaxed);
    let before = hits();
    provider.warm_files_at_commits(&groups, &context).await;
    // One probe of each file's body and one of its link proof.
    assert_eq!(hits() - before, 2 * files.len());
    for name in &files {
        assert_eq!(read(&provider, name, &context).await, name.as_bytes());
    }
    assert_eq!(graphql_requests(&server).await, 1);
    assert_eq!(rest_requests(&server).await, 0);
}

#[tokio::test]
async fn a_shared_pin_does_not_merge_repositories_or_case_distinct_paths() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(Repositories(vec![("a", COMMIT, Answers::default())]))
        .mount(&server)
        .await;
    let (provider, _) = keeping_provider(&server).await;
    let files = paths(&["src/a.rs", "src/A.rs"]);
    let groups =
        [("a", "b"), ("a", "other"), ("c", "b")].map(|(owner, repo)| crate::FilesAtCommit {
            owner,
            repo,
            commit: COMMIT,
            paths: &files,
        });
    provider.warm_files_at_commits(&groups, &context()).await;
    let requests = server.received_requests().await.expect("requests");
    assert_eq!(requests.len(), 1);
    let body: Value = serde_json::from_slice(&requests[0].body).expect("GraphQL");
    let variables = body["variables"].as_object().expect("variables");
    assert_eq!(variables.keys().filter(|k| k.starts_with('d')).count(), 0);
    assert_eq!(
        variables.keys().filter(|k| k.starts_with('c')).count(),
        groups.len()
    );
    assert_eq!(
        variables.keys().filter(|k| k.starts_with('f')).count(),
        groups.len() * files.len()
    );
}

#[tokio::test]
async fn files_spanning_multiple_graphql_chunks_all_warm_and_read_with_zero_rest() {
    let server = MockServer::start().await;
    let mut answers = Answers::default();
    let mut rest = GitRepository::new();
    let files: Vec<(String, String)> = (0..15)
        .map(|index| {
            (
                format!("src/f_{index:02}.rs"),
                format!("pub const V{index}: usize = {index};\n"),
            )
        })
        .collect();
    for (path, text) in &files {
        answers = answers.file(path, text);
        rest = rest.file(path, text);
    }
    mount(&server, answers, rest).await;
    let (provider, _) = keeping_provider(&server).await;
    let context = context();
    let names: Vec<String> = files.iter().map(|(path, _)| path.clone()).collect();
    warm(&provider, &names, &context).await;
    assert_eq!(graphql_requests(&server).await, 2);
    for (path, text) in &files {
        assert_eq!(read(&provider, path, &context).await, text.as_bytes());
    }
    assert_eq!(rest_requests(&server).await, 0);
}

/// A regular file whose bytes the answer cannot vouch for (cut past GitHub's
/// text limit, or binary) is still typed by its `Commit.file` tree entry in
/// that answer: its read asks REST for its bytes alone, never for a tree. A
/// link entry is typed by no such proof, so its read checks the path by REST
/// as before.
#[tokio::test]
async fn an_unvouched_regular_file_is_read_with_its_contents_request_alone() {
    let text = "x\n";
    let cases: [Case; 2] = [
        (
            "a cut text",
            Box::new(|answers| {
                answers.altered("src/x.rs", |blob| blob["isTruncated"] = json!(true))
            }),
        ),
        (
            "a binary blob",
            Box::new(|answers| {
                answers.altered("src/x.rs", |blob| {
                    blob["isBinary"] = json!(true);
                    blob["text"] = Value::Null;
                })
            }),
        ),
    ];
    for (case, alter) in cases {
        let server = MockServer::start().await;
        mount(
            &server,
            alter(Answers::default().file("src/x.rs", text)),
            GitRepository::new().file("src/x.rs", text),
        )
        .await;
        let (provider, _) = keeping_provider(&server).await;
        let context = context();
        warm(&provider, &paths(&["src/x.rs"]), &context).await;
        assert_eq!(graphql_requests(&server).await, 1, "{case}");
        assert_eq!(read(&provider, "src/x.rs", &context).await, text.as_bytes());
        let rest = server
            .received_requests()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|request| request.url.path() != "/api/graphql")
            .map(|request| request.url.path().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(rest.len(), 1, "{case}: {rest:?}");
        assert!(rest[0].contains("/contents/"), "{case}: {rest:?}");
    }
    // A link entry proves nothing: the read asks the tree itself.
    let server = MockServer::start().await;
    mount(
        &server,
        Answers::default()
            .file("src/x.rs", text)
            .mode("src/x.rs", 0o120_000),
        GitRepository::new().file("src/x.rs", text),
    )
    .await;
    let (provider, _) = keeping_provider(&server).await;
    let context = context();
    warm(&provider, &paths(&["src/x.rs"]), &context).await;
    assert_eq!(read(&provider, "src/x.rs", &context).await, text.as_bytes());
    assert!(
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .any(|request| request.url.path().contains("/git/trees/")),
        "the link check is REST's"
    );
}

/// GitHub refusing the credential itself (a 401) is returned to the caller,
/// which hands it to the reads it warmed for: they would meet it too. Any
/// other failure returns nothing, and the reads ask REST as before.
#[tokio::test]
async fn a_refused_credential_is_returned_and_any_other_failure_is_not() {
    for (status, refused) in [(401, true), (502, false)] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(
                ResponseTemplate::new(status).set_body_json(json!({"message": "Bad credentials"})),
            )
            .mount(&server)
            .await;
        let (provider, _) = keeping_provider(&server).await;
        let group = crate::FilesAtCommit {
            owner: "a",
            repo: "b",
            commit: COMMIT,
            paths: &paths(&["src/a.rs"]),
        };
        let returned = provider.warm_files_at_commits(&[group], &context()).await;
        assert_eq!(
            returned.is_some_and(|error| error.kind == ProviderErrorKind::Authentication),
            refused,
            "{status}"
        );
    }
}

/// `a/b`'s default branch resolving to [`COMMIT`], an answer GitHub lets a
/// repeat revalidate.
async fn mount_head(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/a/b/commits/HEAD"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("etag", "\"head\"")
                .insert_header("cache-control", "private, max-age=60, s-maxage=60")
                .set_body_string(COMMIT),
        )
        .mount(server)
        .await;
}

/// Reads `files` of `a/b` at its default branch ahead.
async fn warm_at_head(
    provider: &GitHubProvider,
    files: &[String],
    context: &RequestContext,
) -> crate::ReadAhead {
    let group = crate::FilesAtRef {
        owner: "a",
        repo: "b",
        reference: None,
        paths: files,
    };
    provider.warm_files_at_refs(&[group], context).await
}

/// Files at a ref are read in one request that names the ref, not its
/// commit, and kept at the commit the answer states: their reads at that
/// commit send nothing. A ref whose resolution is held (fresh or to
/// revalidate) is not read ahead: its files are read at the commit it
/// names, where they may already be kept.
#[tokio::test]
async fn files_at_a_ref_are_read_through_its_commit_unless_its_resolution_is_held() {
    let server = MockServer::start().await;
    let files = [("src/a.rs", "fn a() {}\n"), ("README.md", "# a\n")];
    let mut answers = Answers::default();
    let mut rest = GitRepository::new();
    for (path, text) in files {
        answers = answers.file(path, text);
        rest = rest.file(path, text);
    }
    mount(&server, answers, rest).await;
    mount_head(&server).await;
    let (provider, _) = keeping_provider(&server).await;
    let context = context();
    let names = paths(&files.map(|(path, _)| path));
    let ahead = warm_at_head(&provider, &names, &context).await;
    assert!(
        ahead.refused.is_none() && ahead.unanswered.is_empty(),
        "{ahead:?}"
    );
    let sent = server.received_requests().await.unwrap_or_default();
    assert_eq!(sent.len(), 1, "one GraphQL read and nothing else");
    let body: Value = serde_json::from_slice(&sent[0].body).expect("body");
    assert_eq!(body["variables"]["c0"], "HEAD", "{body}");
    assert!(!body.to_string().contains(COMMIT), "{body}");
    for (path, text) in files {
        assert_eq!(read(&provider, path, &context).await, text.as_bytes());
    }
    assert_eq!(
        rest_requests(&server).await,
        0,
        "every read was vouched for"
    );
    // Once the ref's resolution is held, nothing is read ahead at the ref.
    let resolved = provider
        .resolve_reference("a", "b", None, &context)
        .await
        .expect("resolved");
    assert_eq!(resolved, COMMIT);
    let ahead = warm_at_head(&provider, &names, &context).await;
    assert!(ahead.unanswered.is_empty(), "{ahead:?}");
    assert_eq!(graphql_requests(&server).await, 1);
}

/// A ref GraphQL names no commit for (or a request it fails) is stated
/// unanswered: its files are not asked of GraphQL again.
#[tokio::test]
async fn a_ref_the_answer_names_no_commit_for_is_unanswered() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"data": {"r0": {"c0": null}}, "errors": [
                {"message": "missing", "path": ["r0", "c0"]}
            ]}),
        ))
        .mount(&server)
        .await;
    let (provider, _) = keeping_provider(&server).await;
    let context = context();
    let ahead = warm_at_head(&provider, &paths(&["src/a.rs"]), &context).await;
    assert_eq!(ahead.unanswered, vec![0], "{ahead:?}");
    assert_eq!(graphql_requests(&server).await, 1);
}

/// A read ahead at a ref says which files it spoke for, at the commit it
/// states and no other: a file that exists and one that does not. It is not
/// asked of them again there; a file its answer failed is.
#[tokio::test]
async fn a_read_ahead_speaks_for_its_files_at_the_commit_it_states_alone() {
    let server = MockServer::start().await;
    let answers = Answers::default().file("src/a.rs", "fn a() {}\n");
    mount(&server, answers, GitRepository::new()).await;
    let (provider, _) = keeping_provider(&server).await;
    let names = paths(&["src/a.rs", "src/nope.rs"]);
    let ahead = warm_at_head(&provider, &names, &context()).await;
    let other = "f".repeat(40);
    for name in &names {
        assert!(ahead.spoke_for(0, name, COMMIT), "{name}: {ahead:?}");
        assert!(!ahead.spoke_for(0, name, &other), "{name}: {ahead:?}");
        assert!(!ahead.spoke_for(1, name, COMMIT), "{name}: {ahead:?}");
    }
    assert!(!ahead.spoke_for(0, "src/b.rs", COMMIT), "{ahead:?}");

    let failing = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"r0": {"c0": {"oid": COMMIT, "f0": null, "f1": null}}},
            "errors": [{"message": "denied", "path": ["r0", "c0", "f0"]}],
        })))
        .mount(&failing)
        .await;
    let (provider, _) = keeping_provider(&failing).await;
    let ahead = warm_at_head(&provider, &names, &context()).await;
    assert!(!ahead.spoke_for(0, "src/a.rs", COMMIT), "{ahead:?}");
    assert!(ahead.spoke_for(0, "src/nope.rs", COMMIT), "{ahead:?}");

    // An error on the repository or commit itself leaves none of its files spoken for.
    let refused = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"r0": {"c0": {"oid": COMMIT, "f0": null, "f1": null}}},
            "errors": [
                {"type": "NOT_FOUND", "message": "absent", "path": ["r0", "c0", "f0"]},
                {"type": "FORBIDDEN", "message": "denied", "path": ["r0", "c0"]},
            ],
        })))
        .mount(&refused)
        .await;
    let (provider, _) = keeping_provider(&refused).await;
    let ahead = warm_at_head(&provider, &names, &context()).await;
    for name in &names {
        assert!(!ahead.spoke_for(0, name, COMMIT), "{name}: {ahead:?}");
    }
}

#[tokio::test]
async fn restricted_batch_cannot_seed_files_or_path_proofs() {
    for (header, value) in [
        ("cache-control", "private, no-store"),
        ("vary", "Accept, *"),
        ("x-github-sso", "partial-results; organizations=7"),
    ] {
        let server = MockServer::start().await;
        let files = ["a.rs", "b.rs", "c.rs"];
        let mut answers = Answers::default();
        for name in files {
            answers = answers.file(name, "restricted");
        }
        let responses = Repositories(vec![("a", COMMIT, answers)]);
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(move |req: &Request| responses.respond(req).insert_header(header, value))
            .mount(&server)
            .await;
        GitRepository::new()
            .file("a.rs", "direct")
            .mount(&server, "a", "b", COMMIT)
            .await;
        let (provider, held) = keeping_provider(&server).await;
        let context = context();
        warm(&provider, &paths(&files), &context).await;
        assert_eq!(graphql_requests(&server).await, 1);
        assert!(held.answers.lock().unwrap().is_empty(), "{header}");
        assert_eq!(read(&provider, "a.rs", &context).await, b"direct");
        assert!(rest_requests(&server).await > 0);
    }
}

#[tokio::test]
async fn low_graphql_quota_skips_optional_file_warm_when_remaining_cannot_cover_chunks() {
    let server = MockServer::start().await;
    let count = crate::FILES_PER_REQUEST + 1;
    let mut answers = Answers::default();
    let mut rest = GitRepository::new();
    let mut names = Vec::with_capacity(count);
    for idx in 0..count {
        let path = format!("src/f{idx}.rs");
        let text = format!("fn f{idx}() {{}}\n");
        answers = answers.file(&path, &text);
        rest = rest.file(&path, &text);
        names.push(path);
    }
    let reset = (crate::tests::epoch_secs() + 3600).to_string();
    let responses = Repositories(vec![("a", COMMIT, answers)]);
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(move |req: &Request| {
            responses
                .respond(req)
                .insert_header("x-ratelimit-remaining", "2")
                .insert_header("x-ratelimit-reset", reset.as_str())
                .insert_header("x-ratelimit-resource", "graphql")
        })
        .mount(&server)
        .await;
    rest.mount(&server, "a", "b", COMMIT).await;
    mount_head(&server).await;

    let (provider, _) = keeping_provider(&server).await;
    let context = context();

    // Seed observed GraphQL remaining = 2 via a required GraphQL read.
    provider
        .transport
        .execute_graphql("query($o0:String!,$n0:String!,$c0:String!){ r0: repository(owner:$o0,name:$n0){ c0: object(expression:$c0){ ... on Commit { oid } } } }", json!({"o0": "a", "n0": "b", "c0": COMMIT}), &context)
        .await
        .expect("seed quota");
    assert_eq!(graphql_requests(&server).await, 1);

    // 2 chunks planned (`FILES_PER_REQUEST + 1` files) with remaining = 2:
    // both commit warm and ref warm skip GraphQL instead of spending all remaining quota.
    warm(&provider, &names, &context).await;
    let ahead = warm_at_head(&provider, &names, &context).await;
    assert!(ahead.unanswered.is_empty(), "{ahead:?}");
    assert_eq!(
        graphql_requests(&server).await,
        1,
        "2-chunk warm skipped when remaining == 2"
    );
    assert_eq!(
        read(&provider, "src/f0.rs", &context).await,
        b"fn f0() {}\n"
    );
    assert!(rest_requests(&server).await > 0, "file served by REST");

    // A 1-chunk warm (`src/f1.rs` alone) IS covered by remaining = 2 (`2 > 1`).
    let before_rest = rest_requests(&server).await;
    warm(&provider, &paths(&["src/f1.rs"]), &context).await;
    assert_eq!(graphql_requests(&server).await, 2);
    assert_eq!(
        read(&provider, "src/f1.rs", &context).await,
        b"fn f1() {}\n"
    );
    assert_eq!(rest_requests(&server).await, before_rest);
}

#[tokio::test]
async fn nullable_or_omitted_blob_flags_never_vouch_for_bytes_while_preserving_valid_link_proof() {
    let text = "fn ok() {}\n";
    let unknown_flag_cases: [Case; 4] = [
        (
            "isBinary null",
            Box::new(|answers| answers.altered("src/x.rs", |blob| blob["isBinary"] = Value::Null)),
        ),
        (
            "isTruncated null",
            Box::new(|answers| {
                answers.altered("src/x.rs", |blob| blob["isTruncated"] = Value::Null)
            }),
        ),
        (
            "isBinary omitted",
            Box::new(|answers| {
                answers.altered("src/x.rs", |blob| {
                    blob.as_object_mut().expect("blob").remove("isBinary");
                })
            }),
        ),
        (
            "isTruncated omitted",
            Box::new(|answers| {
                answers.altered("src/x.rs", |blob| {
                    blob.as_object_mut().expect("blob").remove("isTruncated");
                })
            }),
        ),
    ];
    for (case, alter) in unknown_flag_cases {
        let server = MockServer::start().await;
        mount(
            &server,
            alter(Answers::default().file("src/x.rs", text)),
            GitRepository::new().file("src/x.rs", text),
        )
        .await;
        let (provider, _) = keeping_provider(&server).await;
        let context = context();
        warm(&provider, &paths(&["src/x.rs"]), &context).await;
        assert_eq!(
            read(&provider, "src/x.rs", &context).await,
            text.as_bytes(),
            "{case}"
        );
        let rest = server
            .received_requests()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|request| request.url.path() != "/api/graphql")
            .map(|request| request.url.path().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            rest.len(),
            1,
            "{case}: bytes must come from REST while link proof skips tree reads ({rest:?})"
        );
        assert!(rest[0].contains("/contents/"), "{case}: {rest:?}");
    }

    // A missing, empty, or oid-mismatched Blob object keeps neither body nor link proof.
    let invalid_blob_cases: [Case; 3] = [
        (
            "mismatched blob oid with null isBinary",
            Box::new(|answers| {
                answers.altered("src/x.rs", |blob| {
                    blob["isBinary"] = Value::Null;
                    blob["oid"] = json!("e".repeat(40));
                })
            }),
        ),
        (
            "null blob object",
            Box::new(|answers| answers.altered("src/x.rs", |blob| *blob = Value::Null)),
        ),
        (
            "non-Blob empty object",
            Box::new(|answers| answers.altered("src/x.rs", |blob| *blob = json!({}))),
        ),
    ];
    for (case, alter) in invalid_blob_cases {
        let server = MockServer::start().await;
        mount(
            &server,
            alter(Answers::default().file("src/x.rs", text)),
            GitRepository::new().file("src/x.rs", text),
        )
        .await;
        let (provider, held) = keeping_provider(&server).await;
        warm(&provider, &paths(&["src/x.rs"]), &context()).await;
        assert!(
            held.answers.lock().unwrap().is_empty(),
            "{case}: must keep neither body nor link proof"
        );
    }
}

#[tokio::test]
async fn graphql_error_paths_attribute_to_file_or_group_and_only_top_level_or_unknown_aliases_drop_chunk()
 {
    const OTHER: &str = "89abcdef0123456789abcdef0123456789abcdef";
    async fn setup_with_error(
        err_path: Value,
    ) -> (
        MockServer,
        GitHubProvider,
        std::sync::Arc<super::links::Held>,
    ) {
        let server = MockServer::start().await;
        let responses = Repositories(vec![
            (
                "a",
                COMMIT,
                Answers::default()
                    .file("src/x.rs", "x\n")
                    .file("src/y.rs", "y\n"),
            ),
            ("c", OTHER, Answers::default().file("src/z.rs", "z\n")),
        ]);
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(move |req: &Request| {
                let req_json: Value = serde_json::from_slice(&req.body).expect("body");
                let query = req_json["query"].as_str().expect("query");
                let vars = req_json["variables"].as_object().expect("vars");
                let mut errors = vec![json!({"message": "injected", "path": err_path})];
                let mut map = serde_json::Map::new();
                for (g, (_, commit_sha, ans)) in responses.0.iter().enumerate() {
                    let repo_key = format!("r{g}");
                    let sel = repository_selection(query, &g.to_string()).expect("sel");
                    let commit_val =
                        ans.commit_entries(commit_sha, sel, vars, &mut errors, &repo_key);
                    let mut repo_obj = serde_json::Map::new();
                    repo_obj.insert(format!("c{g}"), commit_val);
                    map.insert(repo_key, Value::Object(repo_obj));
                }
                ResponseTemplate::new(200).set_body_json(json!({
                    "data": Value::Object(map),
                    "errors": errors,
                }))
            })
            .mount(&server)
            .await;
        GitRepository::new()
            .file("src/x.rs", "x\n")
            .file("src/y.rs", "y\n")
            .mount(&server, "a", "b", COMMIT)
            .await;
        GitRepository::new()
            .file("src/z.rs", "z\n")
            .mount(&server, "c", "d", OTHER)
            .await;
        let (provider, held) = keeping_provider(&server).await;
        let (ab_paths, cd_paths) = (paths(&["src/x.rs", "src/y.rs"]), paths(&["src/z.rs"]));
        let groups = [
            crate::FilesAtCommit {
                owner: "a",
                repo: "b",
                commit: COMMIT,
                paths: &ab_paths,
            },
            crate::FilesAtCommit {
                owner: "c",
                repo: "d",
                commit: OTHER,
                paths: &cd_paths,
            },
        ];
        provider.warm_files_at_commits(&groups, &context()).await;
        (server, provider, held)
    }
    async fn read_z(provider: &GitHubProvider, context: &RequestContext) -> Vec<u8> {
        let req = ContentRequest {
            owner: "c".into(),
            repo: "d".into(),
            path: "src/z.rs".into(),
            reference: Some(OTHER.into()),
        };
        provider
            .get_file_bytes(&req, context)
            .await
            .expect("read z")
            .bytes
            .to_vec()
    }

    // 1. Deeper or non-string segments inside f0 distrust only f0; f1 and r1 stay vouched for.
    for err_path in [
        json!(["r0", "c0", "f0", "object", "text"]),
        json!(["r0", "c0", "f0", 0]),
    ] {
        let (server, provider, _) = setup_with_error(err_path.clone()).await;
        let context = context();
        assert_eq!(
            read(&provider, "src/y.rs", &context).await,
            b"y\n",
            "{err_path}"
        );
        assert_eq!(read_z(&provider, &context).await, b"z\n", "{err_path}");
        assert_eq!(
            rest_requests(&server).await,
            0,
            "{err_path}: f1 and r1 stay vouched for"
        );
        assert_eq!(
            read(&provider, "src/x.rs", &context).await,
            b"x\n",
            "{err_path}"
        );
        assert!(
            rest_requests(&server).await > 0,
            "{err_path}: f0 falls back to REST"
        );
    }

    // 2. Group-level errors under r0/c0 not naming a file alias distrust r0 only; r1 stays vouched for.
    for err_path in [
        json!(["r0", "c0", "oid"]),
        json!(["r0", "c0", 0]),
        json!(["r0", "name"]),
    ] {
        let (server, provider, _) = setup_with_error(err_path.clone()).await;
        let context = context();
        assert_eq!(read_z(&provider, &context).await, b"z\n", "{err_path}");
        assert_eq!(
            rest_requests(&server).await,
            0,
            "{err_path}: r1 must stay vouched for when r0 fails"
        );
        assert_eq!(
            read(&provider, "src/x.rs", &context).await,
            b"x\n",
            "{err_path}"
        );
        assert!(
            rest_requests(&server).await > 0,
            "{err_path}: r0 must fall back to REST"
        );
    }

    // 3. Top-level errors (no path) or aliases not in the document distrust the whole chunk.
    for err_path in [
        json!([]),
        json!(["r99"]),
        json!(["rateLimit"]),
        json!(["r0", "c99"]),
        json!(["r0", "f0"]),
        json!(["r0", "c0", "f99"]),
        json!(["r0", "c0", "f2"]),
        json!(["r0", "c0", "c0"]),
        json!(["r0", "c0", "r0"]),
    ] {
        let (_server, _provider, held) = setup_with_error(err_path.clone()).await;
        assert!(
            held.answers.lock().unwrap().is_empty(),
            "{err_path}: whole chunk must be distrusted"
        );
    }

    // 4. At refs, a deeper NOT_FOUND (`path.len() != 3`, e.g. `["r0", "c0", "f0", "object"]`)
    // is NOT treated as a missing-file answer: f0 is left unspoken-for while sibling files
    // and other groups stay spoken for.
    let ref_server = MockServer::start().await;
    let responses = Repositories(vec![
        (
            "a",
            COMMIT,
            Answers::default()
                .file("src/x.rs", "x\n")
                .file("src/y.rs", "y\n"),
        ),
        ("c", OTHER, Answers::default().file("src/z.rs", "z\n")),
    ]);
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(move |req: &Request| {
            let req_json: Value = serde_json::from_slice(&req.body).expect("body");
            let query = req_json["query"].as_str().expect("query");
            let vars = req_json["variables"].as_object().expect("vars");
            let mut errors = vec![json!({
                "type": "NOT_FOUND",
                "message": "deeper object missing",
                "path": ["r0", "c0", "f0", "object"],
            })];
            let mut map = serde_json::Map::new();
            for (g, (_, commit_sha, ans)) in responses.0.iter().enumerate() {
                let repo_key = format!("r{g}");
                let sel = repository_selection(query, &g.to_string()).expect("sel");
                let commit_val = ans.commit_entries(commit_sha, sel, vars, &mut errors, &repo_key);
                let mut repo_obj = serde_json::Map::new();
                repo_obj.insert(format!("c{g}"), commit_val);
                map.insert(repo_key, Value::Object(repo_obj));
            }
            ResponseTemplate::new(200).set_body_json(json!({
                "data": Value::Object(map),
                "errors": errors,
            }))
        })
        .mount(&ref_server)
        .await;
    let (provider, _) = keeping_provider(&ref_server).await;
    let (ab_paths, cd_paths) = (paths(&["src/x.rs", "src/y.rs"]), paths(&["src/z.rs"]));
    let ref_groups = [
        crate::FilesAtRef {
            owner: "a",
            repo: "b",
            reference: None,
            paths: &ab_paths,
        },
        crate::FilesAtRef {
            owner: "c",
            repo: "d",
            reference: None,
            paths: &cd_paths,
        },
    ];
    let ahead = provider.warm_files_at_refs(&ref_groups, &context()).await;
    assert!(!ahead.spoke_for(0, "src/x.rs", COMMIT), "{ahead:?}");
    assert!(ahead.spoke_for(0, "src/y.rs", COMMIT), "{ahead:?}");
    assert!(ahead.spoke_for(1, "src/z.rs", OTHER), "{ahead:?}");
}
