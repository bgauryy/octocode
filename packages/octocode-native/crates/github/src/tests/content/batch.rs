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

/// GraphQL's view of one repository at [`COMMIT`]: each file's blob as
/// GitHub answers it (`blobs`, which a test may alter) and each folder's tree.
#[derive(Clone, Default)]
struct Answers {
    /// Path → (git mode, blob answer).
    files: BTreeMap<String, (u32, Value)>,
    /// Aliases answered with an error naming them.
    failing: Vec<String>,
    /// Folders whose object is no tree (answered `{}`).
    not_trees: Vec<String>,
}

impl Answers {
    fn file(mut self, path: &str, text: &str) -> Self {
        self.files.insert(
            path.to_owned(),
            (
                0o100_644,
                json!({"oid": oid(text), "byteSize": text.len(), "isBinary": false, "isTruncated": false, "text": text}),
            ),
        );
        self
    }

    fn altered(mut self, path: &str, change: impl FnOnce(&mut Value)) -> Self {
        change(&mut self.files.get_mut(path).expect("file").1);
        self
    }

    fn mode(mut self, path: &str, mode: u32) -> Self {
        self.files.get_mut(path).expect("file").0 = mode;
        self
    }

    fn entries(&self, dir: &str) -> Vec<Value> {
        let mut entries: BTreeMap<String, Value> = BTreeMap::new();
        for (path, (mode, blob)) in &self.files {
            let relative = if dir.is_empty() {
                Some(path.as_str())
            } else {
                path.strip_prefix(&format!("{dir}/"))
            };
            let Some(relative) = relative else { continue };
            match relative.split_once('/') {
                Some((name, _)) => entries.insert(
                    name.to_owned(),
                    json!({"name": name, "mode": 0o040_000, "type": "tree", "oid": "f".repeat(40)}),
                ),
                None => entries.insert(
                    relative.to_owned(),
                    json!({"name": relative, "mode": mode, "type": "blob", "oid": blob["oid"]}),
                ),
            };
        }
        entries.into_values().collect()
    }
}

impl Answers {
    /// The answer of every alias whose expression names `commit`, under
    /// `repository` (the alias `r{g}` its document reads it under).
    fn answer(
        &self,
        commit: &str,
        variables: &serde_json::Map<String, Value>,
        errors: &mut Vec<Value>,
        repository: &str,
    ) -> serde_json::Map<String, Value> {
        let mut objects = serde_json::Map::new();
        for (alias, expression) in variables {
            let Some(expression) = expression.as_str() else {
                continue;
            };
            let file = alias.starts_with('f');
            if !(file || alias.starts_with('d'))
                || !(expression == commit || expression.starts_with(&format!("{commit}:")))
            {
                continue;
            }
            if self.failing.contains(alias) {
                objects.insert(alias.clone(), Value::Null);
                errors.push(json!({"message": "denied", "path": [repository, alias]}));
                continue;
            }
            let at = expression
                .strip_prefix(&format!("{commit}:"))
                .unwrap_or_default();
            let answer = if file {
                self.files
                    .get(at)
                    .map_or(Value::Null, |(_, blob)| blob.clone())
            } else if expression == commit {
                json!({"tree": {"entries": self.entries("")}})
            } else if self.not_trees.iter().any(|folder| folder == at) {
                json!({})
            } else {
                json!({"entries": self.entries(at)})
            };
            objects.insert(alias.clone(), answer);
        }
        objects
    }
}

/// GraphQL for several repositories: `(owner, commit, answers)` each, the
/// group of a document's `r{g}` alias found by its owner variable `o{g}`.
struct Repositories(Vec<(&'static str, &'static str, Answers)>);

impl Answers {
    /// The commit object a ref (`c{g}`) names: [`COMMIT`], each file and
    /// folder read through it (`file(path:)`, the root the empty path). A
    /// path the commit lacks is `null` and a typed error, as GitHub answers.
    fn at_ref(
        &self,
        variables: &serde_json::Map<String, Value>,
        errors: &mut Vec<Value>,
        repository: &str,
    ) -> Value {
        let group = repository.trim_start_matches('r');
        let mut commit = serde_json::Map::new();
        commit.insert("oid".into(), json!(COMMIT));
        for (alias, at) in variables {
            let Some(at) = at.as_str() else { continue };
            let object = if alias.starts_with('f') {
                self.files.get(at).map(|(_, blob)| blob.clone())
            } else if alias.starts_with('d') {
                Some(json!({"entries": self.entries(at)}))
            } else {
                continue;
            };
            let Some(object) = object else {
                commit.insert(alias.clone(), Value::Null);
                errors.push(json!({
                    "type": "NOT_FOUND",
                    "path": [repository, format!("c{group}"), alias],
                    "message": format!("Could not resolve file for path '{at}'."),
                }));
                continue;
            };
            commit.insert(alias.clone(), json!({ "object": object }));
        }
        Value::Object(commit)
    }
}

impl Respond for Repositories {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let body: Value = serde_json::from_slice(&request.body).expect("graphql body");
        let variables = body["variables"].as_object().expect("variables");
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
            if variables.contains_key(&format!("c{group}")) {
                let commit = answers.at_ref(variables, &mut errors, &alias);
                data.insert(alias, json!({ format!("c{group}"): commit }));
                continue;
            }
            let objects = answers.answer(commit, variables, &mut errors, &alias);
            data.insert(alias, Value::Object(objects));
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
    let cases: [Case; 6] = [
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
async fn a_folder_that_is_no_tree_vouches_for_none_of_its_files() {
    let server = MockServer::start().await;
    let mut answers = Answers::default().file("docs/a.md", "a\n");
    // GraphQL resolves the folder to a blob (a link to a directory): no entries.
    answers.not_trees.push("docs".to_owned());
    mount(
        &server,
        answers,
        GitRepository::new().file("docs/a.md", "a\n"),
    )
    .await;
    let (provider, _) = keeping_provider(&server).await;
    let context = context();
    warm(&provider, &paths(&["docs/a.md"]), &context).await;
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
async fn equivalent_pins_share_the_folder_and_file_aliases_before_chunking() {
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
    assert_eq!(variables.keys().filter(|k| k.starts_with('d')).count(), 1);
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
    assert_eq!(
        variables.keys().filter(|k| k.starts_with('d')).count(),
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
/// text limit, or binary) is still typed by its folder's tree in that answer:
/// its read asks REST for its bytes alone, never for a tree. A link entry is
/// typed by no such proof, so its read checks the path by REST as before.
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
            "data": {"r0": {"c0": {"oid": COMMIT, "f0": null, "f1": null, "d0": null}}},
            "errors": [{"message": "denied", "path": ["r0", "c0", "f0"]}],
        })))
        .mount(&failing)
        .await;
    let (provider, _) = keeping_provider(&failing).await;
    let ahead = warm_at_head(&provider, &names, &context()).await;
    assert!(!ahead.spoke_for(0, "src/a.rs", COMMIT), "{ahead:?}");
    assert!(ahead.spoke_for(0, "src/nope.rs", COMMIT), "{ahead:?}");

    // A missing file says nothing where its folder was refused: whether the
    // path is a link's was not answered.
    let refused = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"r0": {"c0": {"oid": COMMIT, "f0": null, "f1": null, "d0": null}}},
            "errors": [
                {"type": "NOT_FOUND", "message": "absent", "path": ["r0", "c0", "f0"]},
                {"type": "FORBIDDEN", "message": "denied", "path": ["r0", "c0", "d0"]},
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
