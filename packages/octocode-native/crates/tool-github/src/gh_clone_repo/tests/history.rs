//! Diff search over a history clone: the pinned commit's history walked in
//! the shared store, blobs fetched into a throwaway one, every page resumed
//! at the commit the last one stopped at.
use super::bench::*;
use super::*;
use crate::gh_search_history::diff::{DiffFailure, Search};
use octocode_runtime_base::security::scan::Passthrough;
use serde_json::{Value, json};

/// Commits `text` to `name` in the fixture's work tree and pushes it.
fn push_file(fixture: &Fixture, name: &str, text: &str, message: &str) -> String {
    let file = fixture.work.join(name);
    fs::create_dir_all(file.parent().expect("parent")).expect("dir");
    fs::write(&file, text).expect("write");
    git(&fixture.work, &["add", "-A"]);
    git(&fixture.work, &["commit", "-m", message]);
    git(&fixture.work, &["push", "origin", "main"]);
    git_output(&fixture.work, &["rev-parse", "HEAD"])
        .trim()
        .to_owned()
}

async fn search(bench: &Bench, provider: &GitHubProvider, row: Value) -> Value {
    search_as(bench, provider, row, ALICE).await
}

async fn search_as(bench: &Bench, provider: &GitHubProvider, row: Value, token: &str) -> Value {
    search_within(bench, provider, row, token, None).await
}

struct ReplyBound(std::time::Instant);
impl octocode_runtime_base::execution::cancel::CancellationCheck for ReplyBound {
    fn check(&self) -> Result<(), String> {
        Ok(())
    }
    fn deadline(&self) -> Option<std::time::Instant> {
        Some(self.0)
    }
}

/// [`search_as`] for a caller whose host stops listening at `bound`, sooner
/// than the request's deadline (`None`: at the deadline).
async fn search_within(
    bench: &Bench,
    provider: &GitHubProvider,
    row: Value,
    token: &str,
    bound: Option<std::time::Instant>,
) -> Value {
    let credential = credential(token);
    let mut request = RequestContext::new(
        octocode_io::budget::RequestBudget::with_timeout(Duration::from_secs(20), 1 << 20),
        Some(credential.clone()),
    );
    if let Some(bound) = bound {
        request = request.with_wait_bound(bound);
    }
    let query: octocode_contract_types::GhSearchHistoryQuery =
        serde_json::from_value(row.clone()).expect("diff query");
    let search = Search::of(&query).unwrap_or_else(|failure| panic!("{}", failure.message));
    let mut setup = bench.setup_as(Some(&credential));
    // As the runtime hands a row its git side.
    let row_setup = std::sync::Arc::get_mut(&mut setup).expect("one holder");
    row_setup.git_limiter = row_setup.git_limiter.clone().for_row(&request);
    if let Some(bound) = bound {
        row_setup.cancellation = std::sync::Arc::new(ReplyBound(bound));
    }
    // The history the runtime pins with ghCloneRepo's machinery.
    let history = super::super::history::history_store(
        provider,
        ("fixture-owner", "fixture-repo"),
        row["ref"].as_str(),
        &request,
        &setup,
    )
    .await
    .unwrap_or_else(|_| panic!("history store"));
    match search.run(&query, &history, &setup, &Passthrough).await {
        Ok(data) => data,
        Err(DiffFailure::Git(error)) => panic!("git: {}", error.message),
        Err(DiffFailure::Provider(failure)) => panic!("provider: {}", failure.message),
    }
}

/// The commits that changed the count of the string are found newest
/// first, and only they: a commit that moves it within a file, or puts it
/// in a credential file the policy withholds, is no match. One row a page
/// walks the history to its first commit, every page resuming the same
/// pinned commit; the last states every commit walked.
#[tokio::test]
async fn a_diff_search_finds_the_commits_that_added_or_removed_a_string() {
    let server = wiremock::MockServer::builder().start().await;
    let bench = Bench::committing(mock_endpoint(&server));
    let fixture = &bench.fixture;
    // GitHub serves any reachable blob by id; the fixture remote must too.
    let bare = fixture
        .bare_url
        .strip_prefix("file://")
        .expect("file URL")
        .to_owned();
    git(
        Path::new(&bare),
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    let added = push_file(fixture, "src/a.rs", "let needle = 1;\n", "add needle");
    let _other = push_file(fixture, "src/b.rs", "unrelated\n", "unrelated change");
    let doubled = push_file(
        fixture,
        "src/a.rs",
        "let needle = 1;\nneedle();\n",
        "use needle twice",
    );
    let _moved = push_file(
        fixture,
        "src/a.rs",
        "needle();\nlet needle = 1;\n",
        "reorder lines",
    );
    let _secret = push_file(fixture, ".env", "TOKEN=needle\n", "add env");
    let removed = push_file(fixture, "src/a.rs", "needle();\n", "drop the binding");
    let head = removed.clone();
    let provider = one_shot_provider(&server);
    answer_commit(&server, "main", ALICE, commit(&head)).await;
    answer_commit(&server, &head, ALICE, commit(&head)).await;
    let mut row = json!({"operation": "diff", "owner": "fixture-owner", "repo": "fixture-repo",
        "matchString": ["needle"], "ref": "main", "limit": 1});
    let mut found = Vec::new();
    let mut changes = Vec::new();
    let mut warnings = Vec::new();
    let mut pages = 0;
    let last = loop {
        pages += 1;
        assert!(pages < 20, "the walk ends");
        let page = search(&bench, &provider, row.clone()).await;
        warnings.extend(
            page["warnings"]
                .as_array()
                .into_iter()
                .flatten()
                .map(ToString::to_string),
        );
        assert_eq!(
            page["commitSha"], head,
            "every page reads the pinned commit"
        );
        for at in 0..page["commits"].as_array().expect("rows").len() {
            // A row is one line: its SHA, then each file's count change.
            let commit = crate::gh_search_history::lines::parse::row(&page, "commits", at);
            found.push(commit["commitSha"].as_str().expect("sha").to_owned());
            changes.push(commit["files"].clone());
        }
        match page["next"]["nextPage"]["input"]["queries"][0].clone() {
            Value::Object(next) => {
                assert_eq!(
                    next["ref"],
                    head.as_str(),
                    "a page resumes the pinned commit"
                );
                row = Value::Object(next);
            }
            _ => break page,
        }
    };
    assert_eq!(found, [removed, doubled, added], "newest first, each once");
    // Each row says whether it removed or added the string, and where.
    assert_eq!(
        changes,
        [
            json!(["-1=src/a.rs"]),
            json!(["+1=src/a.rs"]),
            json!(["+1=src/a.rs"])
        ]
    );
    let walked: usize = git_output(&fixture.work, &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .expect("count");
    assert_eq!(last["searched"]["commits"], walked, "{last}");
    // The page that walked the env commit says its change went unsearched.
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("credential-named")),
        "{warnings:?}"
    );
}

/// A path scope walks only the commits that touch it, and states it.
#[tokio::test]
async fn a_path_scope_searches_only_its_files() {
    let server = wiremock::MockServer::builder().start().await;
    let bench = Bench::committing(mock_endpoint(&server));
    let fixture = &bench.fixture;
    let bare = fixture
        .bare_url
        .strip_prefix("file://")
        .expect("file URL")
        .to_owned();
    git(
        Path::new(&bare),
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    let inside = push_file(fixture, "src/a.rs", "needle\n", "inside");
    let _outside = push_file(fixture, "other/b.rs", "needle\n", "outside");
    let head = push_file(fixture, "README.md", "readme\n", "readme");
    let provider = one_shot_provider(&server);
    answer_commit(&server, "main", ALICE, commit(&head)).await;
    let page = search(
        &bench,
        &provider,
        json!({"operation": "diff", "owner": "fixture-owner", "repo": "fixture-repo",
            "matchString": ["needle"], "ref": "main", "path": "src"}),
    )
    .await;
    assert_eq!(
        crate::gh_search_history::lines::parse::row(&page, "commits", 0)["commitSha"],
        inside
    );
    assert_eq!(page["commits"].as_array().map(Vec::len), Some(1), "{page}");
    assert_eq!(page["searched"]["path"], "src");
    assert!(
        page.get("next").is_none(),
        "the scope's history was walked whole: {page}"
    );
}

#[tokio::test]
async fn repeated_diff_rechecks_git_access_but_reuses_later_counts() {
    let server = wiremock::MockServer::builder().start().await;
    let bench = Bench::committing(mock_endpoint(&server));
    let fixture = &bench.fixture;
    let bare = Path::new(fixture.bare_url.strip_prefix("file://").unwrap());
    git(bare, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    let mut head = push_file(fixture, "example.rs", "needle\n", "first");
    let trees = ["HEAD^{tree}", "HEAD~1^{tree}"].map(|tree| {
        git_output(&fixture.work, &["rev-parse", tree])
            .trim()
            .to_owned()
    });
    // Alternate two trees so both windows contain a real change.
    for i in 0..octocode_github::MAX_PER_PAGE {
        head = git_output(
            &fixture.work,
            &["commit-tree", &trees[1 - i % 2], "-p", &head, "-m", "edit"],
        )
        .trim()
        .to_owned();
    }
    git(
        &fixture.work,
        &["push", "origin", &format!("{head}:refs/heads/main")],
    );
    let provider = one_shot_provider(&server);
    answer_commit(&server, "main", ALICE, commit(&head)).await;
    let row = json!({"operation":"diff","owner":"fixture-owner","repo":"fixture-repo","matchString":["absent"],"ref":"main"});
    let first = search(&bench, &provider, row.clone()).await;
    let cold = bench.clones_seen();
    assert!(first["searched"]["commits"].as_u64().unwrap() > octocode_github::MAX_PER_PAGE as u64);
    assert_eq!(search(&bench, &provider, row.clone()).await, first);
    let warm = bench.clones_seen();
    assert_eq!(
        warm - cold,
        1,
        "the first blob fetch still proves repository access"
    );
    let mut other = row.clone();
    other["matchString"] = json!(["different"]);
    let changed = search(&bench, &provider, other).await;
    assert_eq!(changed["searched"], first["searched"]);
    let different = bench.clones_seen();
    assert_eq!(different - warm, 2, "different terms require new counts");
    answer_commit(&server, "main", BOB, commit(&head)).await;
    assert_eq!(search_as(&bench, &provider, row.clone(), BOB).await, first);
    let switched = bench.clones_seen();
    assert_eq!(
        switched - different,
        2,
        "another token needs both transfers"
    );
    assert_eq!(
        octocode_io::memo::scope_cache_bypass(true, search(&bench, &provider, row.clone())).await,
        first
    );
    assert_eq!(
        bench.clones_seen() - switched,
        2,
        "cache bypass must fetch every window"
    );
}

/// A host that stops listening before the request's deadline gets a page
/// while it listens: past the midpoint of what it waits for, a walk stops
/// after the commits it has read and says where it goes on. Walking those
/// pages reads every commit once and finds what one long walk finds.
#[tokio::test]
async fn a_walk_past_half_its_reply_time_returns_a_page_and_goes_on() {
    let server = wiremock::MockServer::builder().start().await;
    let bench = Bench::committing(mock_endpoint(&server));
    let fixture = &bench.fixture;
    let bare = Path::new(fixture.bare_url.strip_prefix("file://").unwrap());
    git(bare, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    let added = push_file(fixture, "a.rs", "needle\n", "add");
    let mut head = push_file(fixture, "b.rs", "other\n", "other");
    let trees = ["HEAD^{tree}", "HEAD~1^{tree}"].map(|tree| {
        git_output(&fixture.work, &["rev-parse", tree])
            .trim()
            .to_owned()
    });
    // Two more windows of real changes that never touch the needle.
    for i in 0..2 * octocode_github::MAX_PER_PAGE {
        head = git_output(
            &fixture.work,
            &["commit-tree", &trees[1 - i % 2], "-p", &head, "-m", "edit"],
        )
        .trim()
        .to_owned();
    }
    git(&fixture.work, &["reset", "--hard", &head]);
    let removed = push_file(fixture, "a.rs", "gone\n", "remove");
    let walked: usize = git_output(&fixture.work, &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .expect("count");
    let provider = one_shot_provider(&server);
    answer_commit(&server, "main", ALICE, commit(&removed)).await;
    answer_commit(&server, &removed, ALICE, commit(&removed)).await;
    let row = json!({"operation": "diff", "owner": "fixture-owner", "repo": "fixture-repo",
        "matchString": ["needle"], "ref": "main"});
    let shas = |page: &Value| {
        crate::gh_search_history::lines::parse::rows(page, "commits")
            .iter()
            .map(|commit| commit["commitSha"].as_str().expect("sha").to_owned())
            .collect::<Vec<_>>()
    };
    let whole = search(&bench, &provider, row.clone()).await;
    assert!(whole.get("next").is_none(), "{whole}");
    assert_eq!(whole["searched"]["commits"], walked, "{whole}");
    assert_eq!(shas(&whole), [removed, added], "{whole}");
    let (mut found, mut pages, mut at, mut row) = (Vec::new(), 0, 0, row);
    loop {
        let passed = Some(std::time::Instant::now());
        let page = search_within(&bench, &provider, row, ALICE, passed).await;
        pages += 1;
        found.extend(shas(&page));
        let to = page["searched"]["commits"].as_u64().expect("commits");
        assert!(
            to > at && to - at <= octocode_github::MAX_PER_PAGE as u64,
            "each page walks on, and by one window: {page}"
        );
        at = to;
        match page["next"]["nextPage"]["input"]["queries"][0].clone() {
            Value::Object(next) => row = Value::Object(next),
            _ => break,
        }
    }
    assert_eq!(pages, walked.div_ceil(octocode_github::MAX_PER_PAGE));
    assert_eq!(at, walked as u64);
    assert_eq!(found, shas(&whole));
}

/// An empty search says what may hide a match: it is case-sensitive where
/// other searches are not, and a path no commit touches was never searched.
#[tokio::test]
async fn an_empty_diff_search_says_what_may_hide_a_match() {
    let server = wiremock::MockServer::builder().start().await;
    let bench = Bench::committing(mock_endpoint(&server));
    let fixture = &bench.fixture;
    let bare = Path::new(fixture.bare_url.strip_prefix("file://").unwrap());
    git(bare, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    let head = push_file(fixture, "src/env.ts", "loadEnv()\n", "add");
    let provider = one_shot_provider(&server);
    answer_commit(&server, "main", ALICE, commit(&head)).await;
    let read = async |term: &str, path: &str| {
        let row = json!({"operation": "diff", "owner": "fixture-owner", "repo": "fixture-repo",
            "matchString": [term], "ref": "main", "path": path});
        search(&bench, &provider, row).await
    };
    let cased = read("loadenv", "src/env.ts").await;
    assert_eq!(cased["status"], "empty", "{cased}");
    assert!(
        cased["hints"].to_string().contains("case-sensitive"),
        "{cased}"
    );
    // Nothing to spell another way: the search simply found nothing.
    let caseless = read("=>", "src/env.ts").await;
    assert_eq!(caseless["status"], "empty", "{caseless}");
    assert!(caseless.get("hints").is_none(), "{caseless}");
    let missing = read("loadEnv", "src/gone.ts").await;
    assert_eq!(missing["searched"]["commits"], 0, "{missing}");
    assert!(
        missing["hints"].to_string().contains("src/gone.ts"),
        "{missing}"
    );
    let listing = &missing["related"][0];
    assert_eq!(listing["tool"], "ghStructure", "{missing}");
    assert_eq!(listing["input"]["queries"][0]["path"], "src", "{missing}");
    let found = read("loadEnv", "src/env.ts").await;
    assert!(found.get("hints").is_none(), "{found}");
}
