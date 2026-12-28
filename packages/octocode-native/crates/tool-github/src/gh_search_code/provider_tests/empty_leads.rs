//! An empty search's targeted leads (the content search of a path search,
//! the OR split) beside the broadened search, each keeping the full scope.
//! Leads omit fields at their contract default, so a content search's row
//! carries no `matchIn` (its default is `["content"]`).
use super::*;
use octocode_test_support::json_fixture;

/// The scope every row here searches: `octo/demo`, TypeScript under `src`,
/// files named like `greeter`; `match_in` `None` is the default, content.
fn scoped(keywords: &[&str], match_in: Option<&str>) -> serde_json::Value {
    let mut row = json!({
        "owner":"octo","repo":"demo","extensions":["ts"],"path":"src",
        "nameContains":"greeter","keywords":keywords
    });
    if let Some(match_in) = match_in {
        row["matchIn"] = json!([match_in]);
    }
    row
}

/// The broadened search is offered too: the targeted lead is not its
/// replacement.
fn assert_broadened(data: &serde_json::Value) {
    assert!(
        data["related"].as_array().is_some_and(|calls| calls
            .iter()
            .filter(|call| call["tool"] == "ghSearchCode")
            .count()
            >= 2),
        "{data}"
    );
}

/// An empty code search for `row` against the live repository `octo/demo`.
async fn run_empty(row: serde_json::Value) -> octocode_runtime_base::response::result::ToolData {
    let server = MockServer::builder().start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{"total_count": 0, "incomplete_results": false, "items": []}"#,
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/octo/demo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json_fixture(
            r#"{
                "full_name": "octo/demo",
                "default_branch": "main",
                "archived": false
            }"#,
        )))
        .mount(&server)
        .await;
    let provider = one_shot_provider(&server);
    let query: GhSearchCodeQuery = serde_json::from_value(row).expect("query");
    execute(
        &provider,
        &query,
        &default_context(),
        &Passthrough,
        &octocode_runtime_base::policy::discovery::is_sensitive_repository_file,
    )
    .await
    .expect("empty search")
}

/// The related ghSearchCode call whose rows search exactly `variants`.
fn search_of<'a>(
    data: &'a serde_json::Value,
    variants: &[&[&str]],
) -> Option<&'a serde_json::Value> {
    octocode_runtime_base::test_support::checks::find_related_call(data, "ghSearchCode", |input| {
        input["queries"].as_array().is_some_and(|rows| {
            rows.len() == variants.len()
                && rows
                    .iter()
                    .zip(variants)
                    .all(|(row, keywords)| row["keywords"] == json!(keywords))
        })
    })
}

/// A path search of code (`greet(`) leads to the same search of file
/// contents, with every scope field kept, beside the broadened search.
#[tokio::test]
async fn an_empty_path_search_of_code_leads_to_the_content_search() {
    let out = run_empty(scoped(&["greet("], Some("path"))).await;
    assert_broadened(&out.data);
    let found = search_of(&out.data, &[&["greet("]]).unwrap_or_else(|| panic!("{}", out.data));
    assert_eq!(
        found["input"]["queries"],
        json!([scoped(&["greet("], None)]),
        "{}",
        out.data
    );
}

/// Keywords holding OR beside a `matchString`, whose entries are already the
/// row's alternatives, lead to one related call with a row per alternative,
/// each keeping the full scope, beside the broadened search.
#[tokio::test]
async fn an_empty_or_search_leads_to_one_row_per_alternative() {
    let beside = |mut row: serde_json::Value| {
        row["matchString"] = json!(["zz"]);
        row
    };
    let out = run_empty(beside(scoped(&["greet OR Greeter"], Some("content")))).await;
    assert_broadened(&out.data);
    let split =
        search_of(&out.data, &[&["greet"], &["Greeter"]]).unwrap_or_else(|| panic!("{}", out.data));
    assert_eq!(
        split["input"]["queries"],
        json!([
            beside(scoped(&["greet"], None)),
            beside(scoped(&["Greeter"], None))
        ]),
        "{}",
        out.data
    );
}

/// Neither a complete absence nor a switch to the default branch is
/// justified when the requested tree wasn't searched.
#[tokio::test]
async fn pinned_index_miss_preserves_scope_in_coverage_and_recovery() {
    let out = run_empty(
        json!({"owner":"octo","repo":"demo","ref":"v1","matchString":["Greeter"],"path":"src"}),
    )
    .await;
    assert_eq!(out.data["coverage"]["state"], "partial", "{}", out.data);
    let hint = out.data["hints"][0].as_str().expect("actionable recovery");
    assert!(
        hint.contains("Keep ref") && hint.contains("skip index retries"),
        "{hint}"
    );
    let related = out.data["related"].as_array().expect("pinned leads");
    assert!(related.iter().any(|call| call["tool"] == "ghStructure"));
    for call in related {
        for row in call["input"]["queries"].as_array().expect("query list") {
            assert_eq!(row["ref"], "v1", "{call}");
        }
    }
}

/// A name fragment is a filter, never evidence of a file at path/fragment.
#[tokio::test]
async fn incomplete_empty_recovery_never_guesses_a_file_from_a_name_fragment() {
    let out = run_empty(
        json!({"owner":"octo","repo":"demo","ref":"v1", "keywords":["needle"],
                              "path":"src","nameContains":"util"}),
    )
    .await;
    let calls = out.data["related"].as_array().expect("scope recovery");
    assert!(
        !calls.iter().any(|call| call["tool"] == "ghGetFileContent"),
        "{}",
        out.data
    );
    let tree = &octocode_runtime_base::test_support::checks::related_call(
        &out.data,
        "ghStructure",
        |_| true,
    )["input"]["queries"][0];
    assert_eq!(tree["path"], "src");
    assert_eq!(tree["ref"], "v1");
    assert_eq!(tree["include"], json!(["*util*"]));
}

/// A ref naming the default branch was searched: no "not searched" hint,
/// and a ref that differs names the branch the index covers.
#[tokio::test]
async fn a_ref_hint_appears_only_off_the_default_branch() {
    let row = |reference: &str| json!({"owner":"octo","repo":"demo","ref":reference,"keywords":["zzqq"],"path":"src"});
    let hints =
        |out: &octocode_runtime_base::response::result::ToolData| out.data["hints"].to_string();
    let out = run_empty(row("main")).await;
    assert!(!hints(&out).contains("indexes only"), "{}", out.data);
    let out = run_empty(row("dev")).await;
    assert!(
        hints(&out).contains("indexes only the default branch `main`; `dev` was not searched"),
        "{}",
        out.data
    );
}

/// An owner-wide empty search is unproven absence too, stated once in its
/// coverage, and leads to the owner's repositories (there is no one
/// repository to list or clone), which its hint names.
#[tokio::test]
async fn an_empty_owner_search_states_unproven_absence_and_lists_repositories() {
    let out = run_empty(json_fixture(r#"{"owner": "octo", "keywords": ["zzqq"]}"#)).await;
    assert_eq!(out.data["coverage"]["state"], "partial", "{}", out.data);
    assert_eq!(
        out.data["coverage"]["reason"],
        super::super::page_facts::INDEX_RETURNED_NOTHING,
        "{}",
        out.data
    );
    assert!(
        out.diagnostics
            .hints
            .iter()
            .any(|hint| hint.contains("ghSearchRepo") && !hint.contains("unproven")),
        "{:?}",
        out.diagnostics.hints
    );
    let listing = octocode_runtime_base::test_support::checks::related_call(
        &out.data,
        "ghSearchRepo",
        |_| true,
    );
    assert_eq!(
        listing["input"]["queries"][0],
        json!({"operation":"list","owner":"octo","limit":crate::gh_shared::RECOVERY_LIMIT}),
        "{}",
        out.data
    );
}

/// An empty repository row's leads are only those its own values build: a
/// repo-wide miss lists the root, by the name the row asked for when it
/// names one, whether or not it offers the broadened search. Neither row
/// restates the coverage reason in a hint.
#[tokio::test]
async fn an_empty_row_offers_only_its_own_leads_and_no_restated_hint() {
    for (row, include) in [
        (
            json_fixture(
                r#"{
                    "owner": "octo",
                    "repo": "demo",
                    "keywords": ["zzqq"],
                    "nameContains": "x"
                }"#,
            ),
            json!(["*x*"]),
        ),
        (
            json_fixture(r#"{"owner": "octo", "repo": "demo", "keywords": ["zzqq"]}"#),
            serde_json::Value::Null,
        ),
    ] {
        let out = run_empty(row.clone()).await;
        let hints = out.diagnostics.hints.join(" ");
        let listing = &octocode_runtime_base::test_support::checks::related_call(
            &out.data,
            "ghStructure",
            |input| input["queries"][0]["operation"] == "tree",
        )["input"]["queries"][0];
        assert_eq!(listing["path"], "", "{row}: {}", out.data);
        assert_eq!(listing["include"], include, "{row}: {}", out.data);
        assert!(!hints.contains("unproven"), "{row}: {hints}");
        assert!(
            !out.data["hints"].to_string().contains("unproven"),
            "{row}: {}",
            out.data
        );
    }
}

/// `include` globs are read below `path`: a glob that restates `path` finds
/// nothing, and the reply says so once, listing the rebased glob. A row whose
/// globs do not restate `path` carries no such hint.
#[tokio::test]
async fn an_include_that_restates_path_is_told_once_and_listed_rebased() {
    let restating = run_empty(json!({
        "owner":"octo","repo":"demo","keywords":["zzqq"],"path":"src/app",
        "include":["src/app/v4/*.ts"]
    }))
    .await;
    let hints = format!(
        "{} {:?}",
        restating.data["hints"], restating.diagnostics.hints
    );
    assert_eq!(hints.matches("relative to path").count(), 1, "{hints}");
    assert!(hints.contains("src/app/v4/*.ts"), "{hints}");
    let listing = &octocode_runtime_base::test_support::checks::related_call(
        &restating.data,
        "ghStructure",
        |input| input["queries"][0]["operation"] == "tree",
    )["input"]["queries"][0];
    assert_eq!(listing["path"], "src/app", "{}", restating.data);
    assert_eq!(listing["include"], json!(["v4/*.ts"]), "{}", restating.data);
    let plain = run_empty(json!({
        "owner":"octo","repo":"demo","keywords":["zzqq"],"path":"src/app",
        "include":["v4/*.ts"]
    }))
    .await;
    let hints = format!("{} {:?}", plain.data["hints"], plain.diagnostics.hints);
    assert!(!hints.contains("relative to path"), "{hints}");
}

/// Search recovery must obey the same path policy as the file probe.
#[tokio::test]
async fn incomplete_empty_recovery_does_not_offer_a_withheld_read_or_clone() {
    let out = run_empty(
        json!({"owner":"octo","repo":"demo","ref":"v1", "keywords":["needle"],
                              "path":"src/.env"}),
    )
    .await;
    let calls = out.data["related"].as_array().expect("scope recovery");
    assert!(
        calls.iter().all(|call| call["tool"] == "ghStructure"),
        "{}",
        out.data
    );
    let tree = &calls[0]["input"]["queries"][0];
    assert_eq!(tree["path"], "src", "{}", out.data);
    assert_eq!(tree["ref"], "v1");
}
