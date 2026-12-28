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

/// A folder whose entries the page does not show (past `maxDepth`, or on a
/// later page) states how many entries it holds when the listing read them
/// anyway: its real count, every entry below it at every depth, the same
/// whatever filters the listing applies (rated 2026-12-04: `internal/ (0)`
/// for a folder of 6 files under `include`). A depth-2 listing reads its
/// directory's recursive tree, so its folders are counted.
#[tokio::test]
async fn a_folder_the_page_does_not_open_states_its_real_count() {
    let server = repository().await;
    for filters in [
        json!({}),
        json!({"testCode": "exclude"}),
        json!({"include": ["lib/"]}),
    ] {
        for (depth, limit) in [(2, 300), (9, 3)] {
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
            for (folder, count) in counted {
                // The page lists nothing below a folder that states a count.
                let below = format!("{folder}/");
                assert!(
                    !listed
                        .iter()
                        .any(|entry| entry_name(entry) != below && entry.starts_with(&below)),
                    "{folder}: {out}"
                );
                // Its real count: the unfiltered listing of the folder.
                let whole = json!({"path": folder, "maxDepth": 9});
                let opened = list(&server, tree(whole)).await.expect("opened").data;
                assert_eq!(total(&opened), count, "{folder} ({filters}): {opened}");
            }
        }
    }
    // `lib/` keeps `src/lib/` alone; its count is what it holds (2), not
    // the matches inside it.
    let folder = list(
        &server,
        tree(json!({"include": ["lib/"], "maxDepth": 1, "path": "src"})),
    )
    .await
    .expect("listing")
    .data;
    assert_eq!(names(&folder), ["src/lib/"], "{folder}");
    assert!(
        !listed_paths(&folder)
            .iter()
            .any(|entry| entry.ends_with("(0)")),
        "{folder}"
    );
}

/// Counts cost no request (rated 2026-12-04: cold listings 4x slower once
/// every listing read its recursive tree for them). A cold one-level listing
/// sends one plain tree read, as before counts existed, and states its
/// folders without a count (the description says a count is of a folder read);
/// a deeper listing sends its one recursive read; a listing of a commit
/// whose recursive tree is held sends nothing and counts its folders.
#[tokio::test]
async fn counts_are_stated_only_where_no_request_reads_them() {
    let server = repository().await;
    let trees = async || {
        let requests = server.received_requests().await.unwrap_or_default();
        let trees = requests
            .iter()
            .filter(|request| request.url.path().contains("/git/trees/"));
        let (recursive, plain): (Vec<_>, Vec<_>) = trees.partition(|request| {
            request
                .url
                .query()
                .is_some_and(|query| query.contains("recursive"))
        });
        (plain.len(), recursive.len())
    };
    let provider = keeping_provider(&server);
    let cold = listing_with(&provider, json!({"maxDepth": 1})).await;
    assert_eq!(trees().await, (1, 0), "one plain read: {cold}");
    assert!(
        !listed_paths(&cold)
            .iter()
            .any(|entry| entry.ends_with(')') && entry.contains("/ (")),
        "no count without a read of it: {cold}"
    );
    assert!(
        cold.get("warnings").is_none(),
        "the entries say it themselves: {cold}"
    );
    let deep = listing_with(&provider, json!({"maxDepth": 2})).await;
    assert_eq!(trees().await, (1, 1), "one recursive read: {deep}");
    let sent = server.received_requests().await.unwrap_or_default().len();
    let held = listing_with(&provider, json!({"maxDepth": 1})).await;
    assert_eq!(
        server.received_requests().await.unwrap_or_default().len(),
        sent,
        "a held tree answers with nothing sent: {held}"
    );
    assert!(
        listed_paths(&held).iter().any(|entry| entry == "docs/ (3)"),
        "a held tree counts for free: {held}"
    );
    assert!(held.get("warnings").is_none(), "{held}");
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
/// it, one level deep too, with nothing sent, and the same entries a fresh
/// read of the listed folder answers. A path the held tree does not hold as a
/// folder is left to the reads, which name what it is.
#[tokio::test]
async fn a_held_tree_answers_a_listing_below_it_unasked_with_the_same_bytes() {
    let server = repository().await;
    let provider = keeping_provider(&server);
    let sent = async || server.received_requests().await.unwrap_or_default().len();
    // A deep listing reads the recursive tree, which then answers the rest.
    listing_with(&provider, json!({"maxDepth": 2})).await;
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
        // The same entries; the held tree also counts the folders a fresh
        // one-level read leaves uncounted.
        assert_eq!(names(&held), names(&fresh), "{fields}");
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

#[tokio::test]
async fn path_regex_filters_below_the_base_without_pruning_ancestors() {
    let server = repository().await;
    let mut scope =
        json!({"path":"src","pathRegex":"^lib/core","include":["*.ts"],"testCode":"exclude"});
    let out = list(&server, tree(scope.clone()))
        .await
        .expect("listing")
        .data;
    assert_eq!(names(&out), ["src/lib/core.ts"], "{out}");
    scope["maxDepth"] = json!(1);
    let shallow = list(&server, tree(scope))
        .await
        .expect("bounded listing")
        .data;
    assert!(names(&shallow).is_empty(), "{shallow}");
}

#[tokio::test]
async fn path_regex_alone_reaches_nested_hits_and_survives_the_page_cursor() {
    let server = repository().await;
    let expression = "^lib/core.*[.]ts$";
    let row = tree(json!({"path":"src","pathRegex":expression,"limit":1}));
    let first = list(&server, row).await.expect("first page").data;
    let next = first
        .pointer("/next/nextPage/input/queries/0")
        .expect("next page");
    assert_eq!(next["pathRegex"], expression);
    assert_eq!(next["ref"], SHA);
    let second = list(&server, next.clone()).await.expect("second page").data;
    let mut all = names(&first);
    all.extend(names(&second));
    assert_eq!(all, ["src/lib/core.spec.ts", "src/lib/core.ts"]);
}
