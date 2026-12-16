//! Provider-backed ghSearchCode tests, one child module per behavior, and their shared fixtures.
use super::{GhSearchCodeQuery, execute};
use crate::gh_shared::test_support::{default_context, one_shot_provider};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use octocode_runtime_base::security::scan::Passthrough;
use octocode_test_support::mock_http::Delayed;
use serde_json::json;
use std::time::Duration;
use wiremock::matchers::{method, path, query_param, query_param_contains};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn paths_of(out: &octocode_runtime_base::response::result::ToolData) -> Vec<String> {
    out.data["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| row["path"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// GitHub's answer to one caller page of a code search (page `page` at
/// `limit` a page, listing `names` in `a/b` of `total` matches) as the
/// transport asks for it: the `MAX_PER_PAGE` provider page holding it, other
/// files before it. Served once, so mounts in walk order are the successive
/// answers of a search whose results move between page reads.
async fn mount_answer(
    server: &MockServer,
    page: usize,
    limit: usize,
    total: usize,
    names: &[&str],
) {
    let offset = (page - 1) * limit;
    // Every read of a code search asks for whole provider pages of one size.
    let per = octocode_github::MAX_PER_PAGE;
    let provider_page = offset / per + 1;
    let items = (0..offset - (provider_page - 1) * per)
        .map(|slot| format!("slot{slot}.rs"))
        .chain(names.iter().map(|name| (*name).to_owned()))
        .map(|name| {
            json!({"name":name,"path":name,"sha":"1","html_url":"https://x",
             "repository":{"full_name":"a/b","html_url":"https://x","url":"https://x"}})
        })
        .collect::<Vec<_>>();
    Mock::given(method("GET"))
        .and(path("/api/v3/search/code"))
        .and(query_param("page", provider_page.to_string()))
        .and(query_param("per_page", per.to_string()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total_count":total,"incomplete_results":false,"items":items
        })))
        .up_to_n_times(1)
        .mount(server)
        .await;
}

/// A search whose `q` holds exactly `expected`'s terms, in any order: the
/// transport sends a search's terms in one order (phrases here hold no
/// space).
struct Terms(&'static str);

impl wiremock::Match for Terms {
    fn matches(&self, request: &wiremock::Request) -> bool {
        let sorted = |q: &str| {
            let mut terms = q.split_whitespace().collect::<Vec<_>>();
            terms.sort_unstable();
            terms.join(" ")
        };
        request
            .url
            .query_pairs()
            .find(|(key, _)| key == "q")
            .is_some_and(|(_, q)| sorted(&q) == sorted(self.0))
    }
}

/// The row `out`'s `next.nextPage` resumes, as the issued cursor replays it
/// (the saved-request path, which alone accepts private progress).
fn next_page(out: &octocode_runtime_base::response::result::ToolData) -> GhSearchCodeQuery {
    let input = out.data["next"]["nextPage"]["input"].clone();
    assert!(input.is_object(), "no next.nextPage: {}", out.data);
    let prepared = octocode_runtime_base::contracts::validate_saved("ghSearchCode", input)
        .expect("the continuation is a valid saved request");
    serde_json::from_value(prepared["queries"][0].clone()).expect("query")
}

mod alternatives;
mod backed;
mod cut_reads;
mod empty;
mod empty_leads;
mod filters;
mod huge;
mod index_limit;
mod oversized;
mod owner_wide;
mod pages;
mod path_scope;
mod ref_commits;
mod repeat_reads;
mod requests;
mod shared_rows;
mod spelling;
mod walk;
mod window;
mod withheld;

/// A search the code-search quota refused that names a file also leads to
/// reading that file for the same terms, which spends no search quota; a
/// folder path leads to no read.
#[test]
fn a_quota_refused_search_of_a_file_leads_to_reading_it() {
    use crate::gh_shared::GhFailure;
    use octocode_github::{ProviderError, ProviderErrorKind};
    let refused = || {
        GhFailure::new(
            ProviderError::new(ProviderErrorKind::RateLimited, "quota"),
            "quota",
        )
    };
    let query = |path: &str| -> GhSearchCodeQuery {
        serde_json::from_value(
            json!({"owner": "o", "repo": "r", "keywords": ["onRequest"], "path": path}),
        )
        .expect("query")
    };
    let readable = |_: &str| false;
    let failure = super::with_file_read(refused(), &query("docs/Lifecycle.md"), &readable);
    let calls = failure.calls.expect("a lead");
    assert_eq!(calls["readFile"]["tool"], "ghGetFileContent", "{calls}");
    let row = &calls["readFile"]["input"]["queries"][0];
    assert_eq!(row["path"], "docs/Lifecycle.md", "{calls}");
    assert_eq!(row["matchString"], json!(["onRequest"]), "{calls}");
    for path in ["docs", "docs/v1.2"] {
        let folder = super::with_file_read(refused(), &query(path), &readable);
        assert!(folder.calls.is_none(), "{:?}", folder.calls);
    }
    // A path the policy withholds is never offered as a read: its read is
    // refused, so the lead cannot help.
    let withheld = |_: &str| true;
    let refused_read = super::with_file_read(refused(), &query("docs/Lifecycle.md"), &withheld);
    assert!(refused_read.calls.is_none(), "{:?}", refused_read.calls);
}

#[test]
fn a_provider_gap_read_keeps_the_search_ref_and_literal_alternatives() {
    use octocode_github::{ProviderError, ProviderErrorKind};
    let refused = crate::gh_shared::GhFailure::new(
        ProviderError::new(ProviderErrorKind::RateLimited, "quota"),
        "quota",
    );
    let query = serde_json::from_value(json!({"owner":"o","repo":"r","ref":SHA,
        "keywords":["parseURL"],"matchString":["lexer","parser"],"path":"src/read.rs"}))
    .expect("query");
    let failure = super::with_file_read(refused, &query, &|_| false);
    let calls = failure.calls.expect("a read");
    let row = &calls["readFile"]["input"]["queries"][0];
    assert_eq!(row["ref"], SHA, "{calls}");
    assert_eq!(
        row["matchString"],
        json!(["parseURL", "lexer", "parser"]),
        "{calls}"
    );
    assert_eq!(row["caseMode"], "insensitive", "{calls}");
}
