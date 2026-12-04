//! Where one page of repositories stands: its pagination, partial facts and warnings.
use crate::gh_shared::{SearchCompleteness, apply_partial, push_warning_front};
use octocode_contract_types::GhSearchRepoQuery;
use octocode_engine::num::saturating_u64;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::paging::push_warnings;
use serde_json::{Value, json};

/// Where one page of repositories stands.
pub(super) struct RepoPage {
    /// The provider row the page starts at (an owner listing's
    /// archive-filtered rows included).
    pub(super) offset: usize,
    /// The provider row the next page starts at, when one follows.
    pub(super) next: Option<usize>,
    /// GitHub's own match count; an owner listing reports none.
    pub(super) matched: usize,
    /// A search's results within the 1,000-result window (a last page may
    /// run past 1,000); an owner listing's repositories, archived ones
    /// included, when its first page counted them.
    pub(super) total: Option<usize>,
    pub(super) incomplete: bool,
    /// Organizations GitHub withheld from the answer (SAML enforcement).
    pub(super) sso_partial: Vec<u64>,
    /// Rows the owner listing's archive filter left out of this page's span.
    pub(super) archive_filtered: usize,
    /// No rows though the search (or the listing's earlier pages) has some:
    /// the shared response stage restarts it.
    pub(super) past_end: bool,
}

impl RepoPage {
    /// The rows and their `pagination`: the page starts at its offset in
    /// the provider's order and holds the rows shown; a search states its
    /// reachable total, an owner listing its repository count on its first
    /// page (the listing is ordered by latest push: the `owner` description
    /// says so).
    pub(super) fn value(&self, repositories: Vec<Value>) -> Value {
        use octocode_runtime_base::response::pages::PageFacts;
        let start = self
            .total
            .map_or(self.offset, |total| self.offset.min(total));
        let mut facts = PageFacts::open(start, repositories.len(), self.next.is_some());
        if let Some(total) = self.total {
            facts = facts.with_total(total);
        }
        let pagination = facts.out_of_range(self.past_end).to_value();
        json!({"repositories": repositories, "pagination": pagination})
    }

    /// The provider's partial facts and the page's warnings: the rows a
    /// listing's archive filter left out (a filter, never a gap), a language
    /// filter GitHub ignored. GitHub's incomplete-results retry replays this
    /// page from its own offset.
    pub(super) fn disclose(
        &self,
        value: &mut Value,
        query: &GhSearchRepoQuery,
        ignored: Option<String>,
    ) {
        apply_partial(
            value,
            query,
            &SearchCompleteness {
                tool: ToolId::GhSearchRepo,
                matched: self.matched,
                reachable: self.total.unwrap_or(0),
                incomplete: self.incomplete,
                page: 1,
                has_more: self.next.is_some(),
                subject: "repository",
            },
        );
        if value.pointer("/calls/retry").is_some() {
            value["calls"]["retry"] =
                octocode_runtime_base::response::result::Continuation::continued(
                    ToolId::GhSearchRepo,
                    octocode_runtime_base::response::result::query_row(query, &[]),
                )
                .build();
        }
        state_cap_once(value);
        if self.archive_filtered > 0 {
            use octocode_contract_types::GitHubArchive;
            let archive = super::access::archive(query);
            let (mode, one, many) = match archive {
                GitHubArchive::Only => (
                    "only",
                    "non-archived repository",
                    "non-archived repositories",
                ),
                GitHubArchive::Exclude => {
                    ("exclude", "archived repository", "archived repositories")
                }
                // Nothing is filtered when archived rows are included.
                GitHubArchive::Include => ("include", "repository", "repositories"),
            };
            push_warnings(
                value,
                [format!(
                    "filters.archive \"{mode}\" left out {} (a filter, not a gap)",
                    octocode_runtime_base::response::pages::counted(
                        saturating_u64(self.archive_filtered),
                        one,
                        many
                    )
                )],
            );
        }
        push_warnings(value, ignored);
        if let Some(warning) = octocode_github::sso_partial_warning(&self.sso_partial) {
            push_warning_front(value, warning);
        }
    }
}

/// The provider's result cap, stated once. [`apply_partial`] writes it as a
/// warning (the only statement carrying the full match count) and a
/// `partialReasons` entry; the warning stays, beside the `isPartial` and
/// `countScope: "capped"` facts. The reason name would only restate it.
fn state_cap_once(value: &mut Value) {
    const CAP: &str = "providerResultCap";
    let Some(object) = value.as_object_mut() else {
        return;
    };
    let emptied = object
        .get_mut("partialReasons")
        .and_then(Value::as_array_mut)
        .is_some_and(|reasons| {
            reasons.retain(|reason| reason != CAP);
            reasons.is_empty()
        });
    if emptied {
        object.remove("partialReasons");
    }
}
