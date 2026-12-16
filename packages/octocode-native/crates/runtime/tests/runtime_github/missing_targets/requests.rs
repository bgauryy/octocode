//! What a read or listing of a missing path costs, and which requests it may
//! not leave out: a request is left out only when an earlier reply at the
//! same commit proves its answer, so nothing unproven is ever "absent".
use crate::support::{Workspace, call, row_data};
use octocode_test_support::mock_http::GitRepository;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const MOVED: &str = "89abcdef0123456789abcdef0123456789abcdef";
const REPO: &str = "/api/v3/repos/a/b";
const TEXT: &str = "fn a() {}\n";
/// The git blob id of [`TEXT`].
const BLOB: &str = "ca05282d78fc4edbdc73e5ec2ce1fe1e16725e42";

/// The requests one row sent, by what they ask.
#[derive(Debug, Eq, PartialEq)]
struct Sent {
    head: usize,
    repository: usize,
    graphql: usize,
    trees: usize,
    contents: usize,
}

/// GraphQL's view of `a/b`, whose `HEAD` is `head`: `src/a.rs` and its
/// folder, and no other path. Read through a ref, a path it lacks is `null`
/// and a typed error; read as `<sha>:<path>`, `null` alone, as GitHub does.
fn graphql(request: &Request, head: &str) -> ResponseTemplate {
    let body: Value = serde_json::from_slice(&request.body).expect("graphql body");
    let variables = body["variables"].as_object().expect("variables");
    let at_ref = variables.contains_key("c0");
    let mut objects = serde_json::Map::new();
    let mut errors = Vec::new();
    for (alias, named) in variables {
        let named = named.as_str().expect("variable");
        let named = named.split_once(':').map_or(named, |(_, at)| at);
        let object = match (alias.chars().next(), named) {
            (Some('f'), "src/a.rs") => {
                json!({"oid": BLOB, "byteSize": TEXT.len(), "isBinary": false, "isTruncated": false, "text": TEXT})
            }
            (Some('d'), "src") => {
                json!({"entries": [{"name": "a.rs", "mode": 0o100_644, "type": "blob", "oid": BLOB}]})
            }
            (Some('f' | 'd'), _) => Value::Null,
            _ => continue,
        };
        let answer = match (at_ref, object.is_null()) {
            (true, false) => json!({ "object": object }),
            (true, true) => {
                errors.push(json!({
                    "type": "NOT_FOUND",
                    "path": ["r0", "c0", alias],
                    "message": format!("Could not resolve file for path '{named}'."),
                }));
                Value::Null
            }
            _ => object,
        };
        objects.insert(alias.clone(), answer);
    }
    let repository = if at_ref {
        objects.insert("oid".into(), json!(head));
        json!({ "c0": objects })
    } else {
        Value::Object(objects)
    };
    ResponseTemplate::new(200).set_body_json(json!({"data": {"r0": repository}, "errors": errors}))
}

/// Runs `tool` on `at` in `a/b` at its default branch: the row, and what it
/// sent. `trees` are git trees answered in place of the repository's own.
async fn run(
    tool: &str,
    at: &str,
    graphql_head: &'static str,
    trees: Vec<(&str, ResponseTemplate)>,
) -> (Value, Sent) {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path(format!("{REPO}/commits/HEAD")))
        .respond_with(ResponseTemplate::new(200).set_body_string(COMMIT))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(REPO))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"default_branch": "main", "full_name": "a/b"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(move |request: &Request| graphql(request, graphql_head))
        .mount(&server)
        .await;
    for (dir, answer) in trees {
        let tree = if dir.is_empty() {
            COMMIT.to_owned()
        } else {
            format!("{COMMIT}:{}", dir.replace('/', "%2F"))
        };
        Mock::given(method("GET"))
            .and(path(format!("{REPO}/git/trees/{tree}")))
            .respond_with(answer)
            .with_priority(1)
            .mount(&server)
            .await;
    }
    GitRepository::new()
        .file("src/a.rs", TEXT)
        .link("link", "src")
        .mount(&server, "a", "b", COMMIT)
        .await;
    let workspace = Workspace::new();
    let runtime = workspace.runtime(&[("GITHUB_API_URL", format!("{}/api/v3", server.uri()))]);
    let mut query = json!({"owner": "a", "repo": "b", "path": at});
    if tool == "ghStructure" {
        query["operation"] = json!("tree");
    }
    let outcome = call(&runtime, tool, query).await.expect("row");
    let row = row_data(&outcome).clone();
    runtime.close().await;
    let requests = server.received_requests().await.unwrap_or_default();
    let count = |asked: &dyn Fn(&str) -> bool| {
        requests
            .iter()
            .filter(|request| asked(request.url.path()))
            .count()
    };
    let sent = Sent {
        head: count(&|at| at.ends_with("/commits/HEAD")),
        repository: count(&|at| at == REPO),
        graphql: count(&|at| at == "/api/graphql"),
        trees: count(&|at| at.contains("/git/trees/")),
        contents: count(&|at| at.contains("/contents/")),
    };
    (row, sent)
}

fn tree(truncated: bool, entries: Value) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .set_body_json(json!({"sha": COMMIT, "truncated": truncated, "tree": entries}))
}

/// A missing file costs three requests: the head, one GraphQL read beside it
/// and the parent's tree. That read names the same commit, so it is not asked
/// again there, and the parent's whole tree lists no such name, so the
/// contents read that could only answer 404 is not sent.
#[tokio::test]
async fn a_missing_file_costs_three_requests() {
    let (row, sent) = run("ghGetFileContent", "src/nope.rs", COMMIT, vec![]).await;
    assert_eq!(row["errorCode"], "notFound", "{row}");
    assert_eq!(row["error"], "Path not found in a/b: src/nope.rs", "{row}");
    let lead = &row["related"][0]["input"]["queries"][0];
    assert_eq!(
        (&lead["path"], &lead["ref"]),
        (&json!("src"), &json!(COMMIT)),
        "{row}"
    );
    let expected = Sent {
        head: 1,
        repository: 0,
        graphql: 1,
        trees: 1,
        contents: 0,
    };
    assert_eq!(sent, expected);
}

/// A missing folder costs four: the head, the repository (its default branch
/// and name), the folder's own tree and its parent's.
#[tokio::test]
async fn a_missing_folder_costs_four_requests() {
    let (row, sent) = run("ghStructure", "src/nope", COMMIT, vec![]).await;
    assert_eq!(row["errorCode"], "notFound", "{row}");
    assert_eq!(row["error"], "Path not found in a/b: src/nope", "{row}");
    let lead = &row["related"][0]["input"]["queries"][0];
    assert_eq!(
        (&lead["path"], &lead["ref"]),
        (&json!("src"), &json!(COMMIT)),
        "{row}"
    );
    let expected = Sent {
        head: 1,
        repository: 1,
        graphql: 0,
        trees: 2,
        contents: 0,
    };
    assert_eq!(sent, expected);
}

/// A file that exists costs what it did: the head and the read beside it.
#[tokio::test]
async fn a_file_that_exists_costs_two_requests() {
    let (row, sent) = run("ghGetFileContent", "src/a.rs", COMMIT, vec![]).await;
    assert!(
        row["content"]
            .as_str()
            .is_some_and(|text| text.contains("fn a()")),
        "{row}"
    );
    let expected = Sent {
        head: 1,
        repository: 0,
        graphql: 1,
        trees: 0,
        contents: 0,
    };
    assert_eq!(sent, expected);
}

/// A read beside the head that answers of another commit proves nothing at
/// the head the row resolved: the files are asked for again at that commit.
#[tokio::test]
async fn a_head_that_moved_is_read_again_at_the_resolved_commit() {
    for at in ["src/nope.rs", "src/a.rs"] {
        let (row, sent) = run("ghGetFileContent", at, MOVED, vec![]).await;
        assert_eq!(sent.graphql, 2, "{at}: {sent:?} {row}");
        assert_eq!(row["errorCode"] == "notFound", at == "src/nope.rs", "{row}");
    }
}

/// With no whole tree of the path's own parent folder, GitHub still answers
/// for the path: below a link, a submodule or a file, or below a folder that
/// is itself missing.
#[tokio::test]
async fn a_path_whose_parent_is_no_folder_is_still_asked_for() {
    let submodule = || {
        tree(
            false,
            json!([{"path": "vendor", "mode": "160000", "type": "commit", "sha": MOVED}]),
        )
    };
    for tool in ["ghGetFileContent", "ghStructure"] {
        for (at, trees) in [
            ("link/nope", vec![]),
            ("vendor/nope", vec![("", submodule())]),
            ("none/nope", vec![]),
            ("src/a.rs/nope", vec![]),
        ] {
            let (row, sent) = run(tool, at, COMMIT, trees).await;
            assert_eq!(sent.contents, 1, "{tool} {at}: {sent:?} {row}");
            assert_eq!(row["errorCode"], "notFound", "{tool} {at}: {row}");
        }
    }
}

/// A parent tree GitHub cut, refused or limited proves nothing absent: the
/// row keeps that failure and never says the path is missing.
#[tokio::test]
async fn a_parent_tree_that_is_no_proof_never_makes_a_path_absent() {
    let refused = |remaining: &str, message: &str| {
        ResponseTemplate::new(403)
            .insert_header("x-ratelimit-remaining", remaining)
            .insert_header("x-ratelimit-reset", "4102444800")
            .set_body_json(json!({ "message": message }))
    };
    for tool in ["ghGetFileContent", "ghStructure"] {
        for (case, answer) in [
            ("truncated", tree(true, json!([]))),
            (
                "forbidden",
                refused("4999", "Resource not accessible by personal access token"),
            ),
            ("rate limited", refused("0", "API rate limit exceeded")),
        ] {
            let trees = vec![("src", answer.clone()), ("", answer)];
            let (row, _) = run(tool, "src/nope", COMMIT, trees).await;
            assert!(row["errorCode"].is_string(), "{tool} {case}: {row}");
            assert_ne!(row["errorCode"], "notFound", "{tool} {case}: {row}");
        }
    }
}

/// The repository's root is a parent folder as any other: its whole tree
/// proves a missing name there too.
#[tokio::test]
async fn a_path_missing_at_the_root_costs_what_one_in_a_folder_does() {
    for tool in ["ghGetFileContent", "ghStructure"] {
        let (_, in_folder) = run(tool, "src/nope", COMMIT, vec![]).await;
        let (row, at_root) = run(tool, "nope", COMMIT, vec![]).await;
        assert_eq!(row["errorCode"], "notFound", "{tool}: {row}");
        assert_eq!(at_root, in_folder, "{tool}");
        assert_eq!(at_root.contents, 0, "{tool}");
    }
}
