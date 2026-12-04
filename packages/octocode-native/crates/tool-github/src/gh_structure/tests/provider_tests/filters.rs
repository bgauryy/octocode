//! Tree filters and folder counts: `exclude` and `testCode` with
//! structureSearch's names and values, each counted; a folder the page does
//! not open states the entries it holds; a held recursive tree answers a
//! listing below it with nothing sent.
use super::*;
use octocode_github::{GitHubBudget, GitHubTransport};
use octocode_runtime_base::response::groups::{entry_fields, entry_name};
use octocode_test_support::mock_http::GitRepository;
use std::sync::Arc;

/// Every convention class once: a JS/TS test name, a test directory, a Go
/// suffix, and production files beside and above them.
const PATHS: [&str; 11] = [
    "README.md",
    "docs/guide.md",
    "docs/api/ref.md",
    "src/app.ts",
    "src/app.test.ts",
    "src/__tests__/util.ts",
    "src/lib/core.ts",
    "src/lib/core.spec.ts",
    "test/helper.js",
    "pkg/server.go",
    "pkg/server_test.go",
];

async fn repository() -> MockServer {
    let server = server().await;
    PATHS
        .iter()
        .fold(GitRepository::new(), |repo, path| repo.file(path, path))
        .mount_trees(&server, "a", "b", SHA)
        .await;
    server
}

fn tree(fields: Value) -> Value {
    let mut row = json!({"operation": "tree", "owner": "a", "repo": "b", "ref": SHA});
    for (key, value) in fields.as_object().expect("fields") {
        row[key] = value.clone();
    }
    row
}

/// The listed paths with their fields cut off (a folder keeps its `/`).
fn names(data: &Value) -> Vec<String> {
    listed_paths(data)
        .iter()
        .map(|entry| entry_name(entry).to_owned())
        .collect()
}

/// Entries a listing counts in all: files and folders.
fn total(data: &Value) -> u64 {
    data["summary"]["fileCount"].as_u64().unwrap_or(0)
        + data["summary"]["dirCount"].as_u64().unwrap_or(0)
}

#[tokio::test]
async fn exclude_and_test_code_leave_entries_out_and_count_each() {
    let server = repository().await;
    let all = list(&server, tree(json!({"maxDepth": 9})))
        .await
        .expect("listing")
        .data;
    let filtered = list(
        &server,
        tree(json!({"maxDepth": 9, "exclude": ["docs"], "testCode": "exclude"})),
    )
    .await
    .expect("filtered listing")
    .data;
    assert_eq!(
        names(&filtered),
        [
            "README.md",
            "pkg/",
            "src/",
            "pkg/server.go",
            "src/app.ts",
            "src/lib/",
            "src/lib/core.ts"
        ],
        "{filtered}"
    );
    // A pruned folder is left out with all it holds; what testCode left out
    // is counted apart; together they are what the filters removed.
    assert_eq!(filtered["excludedCount"], 4, "{filtered}");
    let tests = filtered["testCodeExcluded"]["files"]
        .as_u64()
        .expect("testCode count");
    assert_eq!(
        total(&filtered) + 4 + tests,
        total(&all),
        "{filtered}\n{all}"
    );

    let only = list(&server, tree(json!({"maxDepth": 9, "testCode": "only"})))
        .await
        .expect("test-only listing")
        .data;
    assert_eq!(
        names(&only),
        [
            "test/",
            "pkg/server_test.go",
            "src/__tests__/",
            "src/app.test.ts",
            "src/__tests__/util.ts",
            "src/lib/core.spec.ts",
            "test/helper.js"
        ],
        "{only}"
    );
    assert!(only.get("excludedCount").is_none(), "{only}");
    assert_eq!(
        total(&only) + only["testCodeExcluded"]["files"].as_u64().expect("count"),
        total(&all),
        "{only}"
    );
    // An unfiltered listing states neither count.
    for field in ["excludedCount", "testCodeExcluded"] {
        assert!(all.get(field).is_none(), "{field}: {all}");
    }
}

/// `!x` in exclude means `x`, and a glob with a `/` reads the path below
/// the listed directory, as on the local walks.
#[tokio::test]
async fn exclude_globs_read_like_the_local_walks() {
    let server = repository().await;
    let out = list(
        &server,
        tree(json!({"path": "src", "maxDepth": 9, "exclude": ["!*.spec.ts", "lib/core.ts"]})),
    )
    .await
    .expect("listing")
    .data;
    let listed = names(&out);
    for gone in ["src/lib/core.spec.ts", "src/lib/core.ts"] {
        assert!(!listed.iter().any(|path| path == gone), "{gone}: {out}");
    }
    assert!(listed.iter().any(|path| path == "src/lib/"), "{out}");
    assert_eq!(out["excludedCount"], 2, "{out}");
}

/// A folder whose entries the listing does not show (past `maxDepth`, or on
/// a later page) states how many entries it holds: the same count a full
/// listing of that folder with the same filters gives.
#[tokio::test]
async fn a_folder_the_page_does_not_open_states_what_it_holds() {
    let server = repository().await;
    for filters in [json!({}), json!({"testCode": "exclude"})] {
        for (depth, limit) in [(1, 300), (9, 3)] {
            let mut fields = filters.clone();
            fields["maxDepth"] = json!(depth);
            fields["limit"] = json!(limit);
            let out = list(&server, tree(fields)).await.expect("listing").data;
            let listed = listed_paths(&out);
            let counted = listed
                .iter()
                .filter_map(|entry| {
                    let (name, count) = entry_fields(entry)?;
                    let folder = name.strip_suffix('/')?;
                    Some((folder.to_owned(), count.parse::<u64>().expect("a count")))
                })
                .collect::<Vec<_>>();
            assert!(!counted.is_empty(), "{filters} {depth}: {out}");
            for (folder, count) in counted {
                // The page lists nothing below a folder that states a count.
                let below = format!("{folder}/");
                assert!(
                    !listed
                        .iter()
                        .any(|entry| entry_name(entry) != below && entry.starts_with(&below)),
                    "{folder}: {out}"
                );
                let mut whole = filters.clone();
                whole["path"] = json!(folder);
                whole["maxDepth"] = json!(9);
                let opened = list(&server, tree(whole)).await.expect("opened").data;
                assert_eq!(total(&opened), count, "{folder} ({filters}): {opened}");
            }
            // A folder the page opens states nothing.
            for entry in &listed {
                if let Some(folder) = entry.strip_suffix('/') {
                    assert!(
                        listed
                            .iter()
                            .any(|other| other.starts_with(&format!("{folder}/"))),
                        "{entry} is open yet states no count: {out}"
                    );
                }
            }
        }
    }
}

fn keeping_provider(server: &MockServer) -> GitHubProvider {
    let mut transport = GitHubTransport::new(
        crate::gh_shared::test_support::mock_endpoint(server),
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

async fn listing_with(provider: &GitHubProvider, fields: Value) -> Value {
    let home = tempfile::tempdir().expect("home");
    execute(
        provider,
        &query(tree(fields)),
        &default_context(),
        home.path(),
        None,
    )
    .await
    .expect("listing")
    .data
}

/// A recursive tree of the commit already held answers every listing below
/// it, one level deep too, with nothing sent, and the same bytes a fresh read
/// of the listed folder answers. A path the held tree does not hold as a
/// folder is left to the reads, which name what it is.
#[tokio::test]
async fn a_held_tree_answers_a_listing_below_it_unasked_with_the_same_bytes() {
    let server = repository().await;
    let provider = keeping_provider(&server);
    let sent = async || server.received_requests().await.unwrap_or_default().len();
    listing_with(&provider, json!({"maxDepth": 1})).await;
    for fields in [
        json!({"path": "src"}),
        json!({"path": "src", "maxDepth": 1, "testCode": "exclude"}),
        json!({"path": "src/lib", "maxDepth": 3}),
        json!({"maxDepth": 2, "exclude": ["docs"]}),
    ] {
        let before = sent().await;
        let held = listing_with(&provider, fields.clone()).await;
        assert_eq!(sent().await, before, "{fields}: a request was sent");
        let fresh = listing_with(
            &mock_provider(&server, RetryPolicy::default()),
            fields.clone(),
        )
        .await;
        assert_eq!(
            serde_json::to_string(&held).expect("held"),
            serde_json::to_string(&fresh).expect("fresh"),
            "{fields}"
        );
    }
    let home = tempfile::tempdir().expect("home");
    let file = run(
        &provider,
        &query(tree(json!({"path": "README.md"}))),
        Ok(&default_context()),
        home.path(),
        None,
        None,
    )
    .await
    .expect_err("a file is no directory");
    assert_eq!(
        file.error.reason,
        Some(ProviderErrorReason::PathIsFile),
        "{}",
        file.message
    );
}

/// Rated 2026-12-04: `include:["internal/"]` listed the folders alone and
/// no file, with nothing saying why; `internal/**` lists what they hold. A
/// glob ending in `/` matches a folder in the one glob dialect (as on
/// structureSearch), so the listing keeps that meaning and its note names
/// the glob that lists the folders' entries (`**/lib/**`: at any depth, as
/// `lib/` matched), which the next call runs.
#[tokio::test]
async fn a_folder_glob_says_it_lists_folders_and_names_the_glob_for_their_entries() {
    let server = repository().await;
    let folders = list(&server, tree(json!({"include": ["lib/"]})))
        .await
        .expect("listing")
        .data;
    assert_eq!(names(&folders), ["src/lib/"], "{folders}");
    let note = folders["warnings"].to_string();
    assert!(note.contains(r#"\"**/lib/**\""#), "{folders}");
    let entries = list(&server, tree(json!({"include": ["**/lib/**"]})))
        .await
        .expect("listing")
        .data;
    assert_eq!(
        names(&entries),
        ["src/lib/core.spec.ts", "src/lib/core.ts"],
        "{entries}"
    );
    assert!(entries.get("warnings").is_none(), "{entries}");
}
