//! ghSearchHistory tests: search [`terms`] (building, routing, validation),
//! page [`shaping`], and [`provider`]-backed searches and listings.
use super::leads::issue_links_read;
use super::query::resolve_commit_window;
use super::rows::{map_commit_list, map_issue, map_pr};
use super::shape::mark_empty;
use super::*;
use crate::gh_shared::history::history_failure;
use crate::gh_shared::pick_fields;
use crate::gh_shared::test_support::{default_context, one_shot_provider};
use octocode_github::ProviderError;
use octocode_runtime_base::security::scan::Passthrough;
use octocode_test_support::mock_http::mount_json;
use serde_json::{Value, json};

fn search(q: &GhSearchHistoryQuery) -> Result<HistorySearch, ProviderError> {
    HistorySearch::new(q.clone())
}

fn build_query(q: &GhSearchHistoryQuery) -> Result<String, ProviderError> {
    query::build_query(&search(q)?, octocode_github::Deployment::Cloud).map(|search| search.terms)
}

fn should_use_search_for_prs(q: &GhSearchHistoryQuery) -> bool {
    query::should_use_search_for_prs(&search(q).expect("qualifiers"))
}

async fn execute(
    provider: &octocode_github::GitHubProvider,
    query: &GhSearchHistoryQuery,
    context: &RequestContext,
    security: &impl ContentScan,
) -> Result<Value, ProviderError> {
    super::execute(provider, query.clone(), context, security)
        .await
        .map_err(|failure| *failure.error)
}

fn parse(json: &str) -> GhSearchHistoryQuery {
    serde_json::from_str(json).expect("GitHub history search test data should be valid")
}

mod provider;
mod shaping;
mod terms;

/// Redacts `key = "<value>"` only where that context shows, as the real
/// scanner does for a context-named secret; a bare value is invisible to it.
struct ContextOnly;

impl ContentScan for ContextOnly {
    fn sanitize(
        &self,
        text: &str,
        _: &std::path::Path,
    ) -> Result<(String, Vec<String>), (octocode_contract_types::ErrorCode, String)> {
        let clean = text.replace(
            "key = \"c7Tvo+hBKqFYY+kv5ZJr3J1TWDtk\"",
            "key = \"[REDACTED-ENVVARSECRETS]\"",
        );
        Ok((clean, Vec::new()))
    }
}

/// A secret the body names by context is redacted where a title repeats it
/// bare, though no row shows the body: the rows alone would leak it.
#[test]
fn a_secret_named_in_a_body_is_redacted_in_the_title_that_repeats_it() {
    let secret = "c7Tvo+hBKqFYY+kv5ZJr3J1TWDtk";
    let mut items = vec![
        json!({"number": 1, "title": format!("rotate {secret}"), "body": format!("key = \"{secret}\"")}),
        json!({"number": 2, "title": "unrelated", "labels": [{"name": secret}]}),
    ];
    super::rows::sanitize_items(&mut items, &ContextOnly).expect("sanitized");
    let rendered = Value::Array(items.clone()).to_string();
    assert!(!rendered.contains(secret), "{rendered}");
    assert_eq!(items[1]["title"], "unrelated");
    assert_eq!(items[0]["number"], 1);
}

/// A keyword spelled as a qualifier points to the `filters` field that
/// carries it; plain keywords get no hint.
#[test]
fn a_qualifier_keyword_points_to_its_filter() {
    let hints = super::shape::qualifier_keyword_hints(&["author:sharkdp", "parser", "url:x"]);
    assert_eq!(hints.len(), 1, "{hints:?}");
    assert!(hints[0].contains("filters.author"), "{hints:?}");
    let counts = super::shape::qualifier_keyword_hints(&["comments:>50", "reactions:3..9"]);
    let [comments, reactions] = counts.as_slice() else {
        panic!("{counts:?}");
    };
    assert!(
        comments.contains(r#"`filters.commentsCount` to `{"min":51}`"#),
        "{comments}"
    );
    assert!(
        reactions.contains(r#"`filters.reactionCount` to `{"min":3,"max":9}`"#),
        "{reactions}"
    );
}

/// Every filter a qualifier hint names is one the contract declares: a hint
/// that names a missing field sends the agent into a refusal. A request that
/// sets the named filter validates for at least one operation.
#[test]
fn every_qualifier_hint_names_a_declared_filter() {
    for qualifier in super::shape::QUALIFIER_FILTERS {
        for name in qualifier.names {
            let hints = super::shape::qualifier_keyword_hints(&[&format!("{name}:x")]);
            let [hint] = hints.as_slice() else {
                panic!("{name}: {hints:?}");
            };
            let field = hint
                .split("`filters.")
                .nth(1)
                .and_then(|rest| rest.split('`').next())
                .unwrap_or_else(|| panic!("{name}: {hint}"));
            let value = if hint.contains("a list") {
                json!(["x"])
            } else if hint.contains("{min, max}") {
                json!({"min": 1})
            } else {
                json!("x")
            };
            let declared = ["pullRequest", "issue", "commit"]
                .into_iter()
                .any(|operation| {
                    let input = json!({"queries": [{
                        "operation": operation, "owner": "o", "repo": "r",
                        "filters": {field: value.clone()}
                    }]});
                    octocode_runtime_base::contracts::validate("ghSearchHistory", input).is_ok()
                });
            assert!(
                declared,
                "{name} names filters.{field}, which no operation takes: {hint}"
            );
        }
    }
}
