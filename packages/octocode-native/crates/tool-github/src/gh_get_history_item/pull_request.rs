//! `operation: "pullRequest"`: concurrent collection loads (GraphQL first page
//! or REST windows), metadata row, and assembly of the shaped sections.
use super::filter::{FileFilter, FileScope};
use super::graphql::{GraphqlPr, graphql_complete_collection_eligible, graphql_pull_request};
use super::pr_finish::finish_pr;
use super::text::needle;
use super::util::str_at;
use super::{HistoryItemRequest, validation};
use crate::gh_get_history_item::Source;
use crate::gh_get_history_item::gh_get_history_item_query;
use crate::gh_get_history_item::sections::Section;
use crate::gh_shared::history;
use load::{InlineWindow, load_inline, load_pr};
use octocode_github::{ProviderError, RequestContext};
use octocode_runtime_base::response::result::ToolData;
use serde_json::{Value, json};
use shape::shape_pr;

mod files;
mod head_sources;
mod landed;
mod load;
mod shape;

pub(super) use files::FileOutcome;
pub(super) use shape::ShapedPr;

pub(super) async fn pull_request(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    context: &RequestContext,
) -> Result<ToolData, ProviderError> {
    let wants = query.sections();
    let plan = PrPlan::new(query)?;
    // Review comments are REST-only: when GraphQL serves the rest of the
    // read, their first window loads beside it instead of after its answer.
    let (graphql, inline) =
        if graphql_complete_collection_eligible(query) && wants.has(Section::ReviewComments) {
            let (fast, inline) = tokio::try_join!(
                fast_path(source, query, context),
                load_inline(source, query, context, &plan, None),
            )?;
            (fast, InlineWindow::Prefetched(inline))
        } else {
            (
                fast_path(source, query, context).await?,
                InlineWindow::Pending,
            )
        };
    // `sections:["stats"]` states GitHub's whole comment count (`totalCommentsCount`),
    // as ghSearchHistory does, and what bots wrote in each discussion
    // section (`botEntries`): one GraphQL read beside the REST pull request,
    // not after it. REST's `comments` stays the conversation count.
    let summary = wants.has(Section::Stats);
    let (mut loads, counts) = tokio::try_join!(
        load_pr(
            source,
            query,
            context,
            &wants,
            &plan,
            graphql.as_ref(),
            inline,
        ),
        async {
            if summary {
                summary_counts(source, query, context).await
            } else {
                Ok(None)
            }
        },
    )?;
    // GraphQL counts no inline review comment: a first page that does not
    // hold them all reads the count from the REST pull request, so page 1
    // states how many the walk holds.
    if loads.raw.get("review_comments").is_none()
        && loads
            .inline
            .as_ref()
            .is_some_and(|inline| !inline.state.exhausted)
        && !gh_get_history_item_query::later_page(query)
    {
        let pulls = [
            "repos",
            gh_get_history_item_query::owner(query),
            gh_get_history_item_query::repo(query),
            "pulls",
            plan.number.as_str(),
        ];
        let (rest, _) = super::fetch(source, &pulls, &[], context).await?;
        if let Some(count) = rest.get("review_comments") {
            loads.raw["review_comments"] = count.clone();
        }
    }
    let whole_comments = counts.as_ref().and_then(|counts| counts.whole_comments);
    if let Some(count) = whole_comments {
        loads.raw[super::pr_finish::WHOLE_COUNT_KEY] = json!(count);
    }
    let counts_unread = if !summary {
        None
    } else {
        summary_counts_warning(counts.as_ref(), context)
    };
    let (bots, landed) = counts.map_or((None, None), |counts| {
        (counts.bot_entries, counts.landed_commit)
    });
    if let Some(bots) = bots {
        loads.raw[super::pr_finish::BOT_ENTRIES_KEY] = bots;
    }
    let known = match &graphql {
        Some(_) => landed::Known::Served,
        None => landed::Known::Rest(landed),
    };
    let commit_unread =
        landed::settle(source, query, &plan, &mut loads.raw, known, context).await?;
    let head = str_at(&loads.raw, "/head/sha").map(str::to_owned);
    // A pin names the head by its SHA or an abbreviation of it.
    if let Some(pinned) = gh_get_history_item_query::head_sha(&query.query)
        && !head.as_deref().is_some_and(|head| head.starts_with(pinned))
    {
        // The head moved since the first page: nothing shown stays valid.
        return Ok(ToolData::from(
            octocode_runtime_base::response::result::stale_snapshot(
                octocode_runtime_base::response::result::restart_query(
                    octocode_runtime_base::id::ToolId::GhGetHistoryItem,
                    &octocode_runtime_base::response::result::query_row(&query.query, &[]),
                ),
            ),
        ));
    }
    // Past GitHub's cap the PR's commit list holds 250 commits picked from
    // the range, not its first 250: every page of the list is read from the
    // comparison of the PR's base and head, which lists them all in order.
    if past_commit_cap(query, &plan, &loads.raw).is_some() {
        loads.commits = Some(compare_commit_page(source, query, &loads.raw, context).await?);
    }
    let query = &shape::widened(source, query, context, &wants, &plan, &loads).await;
    // The row's patch window fits its share as the row publishes
    // ([`super::window::fit_patches`]): shaping the loads again costs no
    // request unless the commits' own file pages are read with them.
    let refits = !wants.has(Section::CommitFiles);
    let mut fitted = query.clone();
    let mut loads = loads;
    loop {
        let again = refits.then(|| loads.clone());
        let shaped = shape_pr(source, &fitted, context, &wants, &plan, loads).await?;
        let mut data = finish_pr(&fitted, &plan, shaped);
        octocode_runtime_base::response::paging::push_warnings(
            &mut data.data,
            counts_unread
                .clone()
                .into_iter()
                .chain(commit_unread.clone()),
        );
        if let (Some(head), Some(number)) =
            (head.as_deref(), gh_get_history_item_query::number(query))
        {
            pin_head_pages(&mut data.data, head, number);
        }
        let room = refits
            .then(|| super::window::refit(query, &data.data, fitted.patch_room))
            .flatten();
        match (room, again) {
            (Some(room), Some(kept)) => {
                fitted.patch_room = Some(room);
                loads = kept;
            }
            _ => return Ok(data),
        }
    }
}

/// Pins every page of this pull request (`next.*` of the row and of its
/// commits) to the head this read saw: a later page of a moved head is a
/// stale snapshot with `next.restart`, never a mix of two heads. Leads,
/// enrichments and the restart itself stay unpinned.
fn pin_head_pages(value: &mut Value, head: &str, number: u64) {
    match value {
        Value::Object(object) => {
            // Section pages still hold their walks under `next` until
            // publish_section_pages moves them onto the row.
            for (key, child) in object.iter_mut() {
                if !matches!(key.as_str(), "calls" | "next") {
                    if key != "hints" {
                        pin_head_pages(child, head, number);
                    }
                    continue;
                }
                let Some(next) = child.as_object_mut() else {
                    continue;
                };
                let tool = octocode_runtime_base::id::ToolId::GhGetHistoryItem;
                for page in next.values_mut() {
                    if page["kind"] != "continue" || page["tool"] != tool.as_str() {
                        continue;
                    }
                    let rows = page
                        .pointer_mut("/input/queries")
                        .and_then(Value::as_array_mut)
                        .into_iter()
                        .flatten();
                    for row in rows {
                        if row["operation"] == "pullRequest" && row["number"] == number {
                            row["headSha"] = json!(head);
                        }
                    }
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                pin_head_pages(item, head, number);
            }
        }
        _ => {}
    }
}

/// What a summary reads beside the REST pull request, in one GraphQL read.
struct SummaryCounts {
    /// GitHub's whole comment count (`totalCommentsCount`: conversation,
    /// inline review comments and review bodies), the count ghSearchHistory
    /// states and sorts by; `None` when the answer does not state it.
    whole_comments: Option<u64>,
    /// What bots wrote per discussion section ([`super::graphql::bot_entries`]).
    bot_entries: Option<Value>,
    /// Discussion sections whose bot counts could not be read (`comments`,
    /// `reviewComments`, `reviews`, in that order).
    unread_bot_sections: Vec<&'static str>,
    /// The commit of the pull request's merged event.
    landed_commit: Option<String>,
}

fn summary_counts_warning(
    counts: Option<&SummaryCounts>,
    context: &RequestContext,
) -> Option<String> {
    let Some(counts) = counts else {
        return Some(history::summary_counts_unread(context));
    };
    let all_bots_unread = counts.unread_bot_sections.len() == 3;
    if counts.whole_comments.is_none() && counts.unread_bot_sections.is_empty() {
        return Some(history::whole_count_unread(context));
    }
    if counts.whole_comments.is_none() && all_bots_unread {
        return Some(history::summary_counts_unread(context));
    }
    let mut fields = Vec::new();
    if counts.whole_comments.is_none() {
        fields.push("totalCommentsCount");
    }
    if all_bots_unread {
        fields.push("botEntries");
    } else {
        fields.extend_from_slice(&counts.unread_bot_sections);
    }
    let joined = match fields.as_slice() {
        [] => return None,
        [only] => (*only).to_owned(),
        [first, second] => format!("{first} and {second}"),
        [head @ .., last] => format!("{} and {last}", head.join(", ")),
    };
    let because = history::unread_because(context);
    if counts.whole_comments.is_none() {
        Some(format!(
            "{joined} unread ({because}); commentsCount counts the conversation only."
        ))
    } else {
        Some(format!("{joined} unread ({because})."))
    }
}

/// The summary's GraphQL counts (and any follow-up node read of bot-written
/// inline review comment bodies). `None` when GraphQL is unavailable or does
/// not answer; a cancelled or expired request fails the read.
async fn summary_counts(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    context: &RequestContext,
) -> Result<Option<SummaryCounts>, ProviderError> {
    let Some((document, variables)) = super::graphql::summary_read(query) else {
        return Ok(None);
    };
    // GitHub answers GraphQL to a credential only.
    if context.resolved_credential().is_none() || !source.graphql_available(context) {
        return Ok(None);
    }
    match source
        .execute_pull_request_graphql(&document, variables, context)
        .await
    {
        Ok(mut page) => {
            let Some(mut pr) = page
                .data
                .as_mut()
                .and_then(|data| data.pointer_mut("/repository/pullRequest"))
                .map(Value::take)
                .filter(Value::is_object)
            else {
                return Ok(None);
            };
            // An error outside `repository.pullRequest.<field>` leaves no field
            // of the summary read trustworthy.
            let Some(errored) = page
                .errors
                .iter()
                .map(super::graphql::error_field)
                .collect::<Option<Vec<_>>>()
            else {
                return Ok(None);
            };
            let field_errored = |name: &str| errored.contains(&name);
            let connection_missing = |pr: &Value, key: &str| {
                field_errored(key)
                    || !pr
                        .pointer(&format!("/{key}/nodes"))
                        .is_some_and(Value::is_array)
            };
            let comments_unread = connection_missing(&pr, "comments");
            let reviews_unread = connection_missing(&pr, "reviews");
            let threads_errored = connection_missing(&pr, "reviewThreads");
            if let Some(obj) = pr.as_object_mut() {
                if comments_unread {
                    obj.remove("comments");
                }
                if reviews_unread {
                    obj.remove("reviews");
                }
                if threads_errored {
                    obj.remove("reviewThreads");
                }
            }
            let bots = super::graphql::bot_entries(source, &pr, context).await?;
            let inline_unread = threads_errored || bots.inline_unread;
            let mut unread_bot_sections = Vec::new();
            for (unread, label) in [
                (comments_unread, "botEntries.comments"),
                (inline_unread, "botEntries.reviewComments"),
                (reviews_unread, "botEntries.reviews"),
            ] {
                if unread {
                    unread_bot_sections.push(label);
                }
            }
            let whole_comments = (!field_errored("totalCommentsCount"))
                .then(|| pr.get("totalCommentsCount").and_then(Value::as_u64))
                .flatten();
            let landed_commit = (!field_errored("mergedEvent"))
                .then(|| crate::gh_shared::merge_commit::merged_event(&pr).map(str::to_owned))
                .flatten();
            Ok(Some(SummaryCounts {
                whole_comments,
                bot_entries: bots.entries,
                unread_bot_sections,
                landed_commit,
            }))
        }
        Err(error) if error.is_cancelled_or_timed_out() => Err(error),
        Err(_) => Ok(None),
    }
}

/// The GraphQL fast path. REST serves whatever GraphQL could not, a failed
/// fast path included; a cancelled or expired request stops here.
async fn fast_path(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    context: &RequestContext,
) -> Result<Option<GraphqlPr>, ProviderError> {
    match graphql_pull_request(source, query, context).await {
        Err(error) if error.is_cancelled_or_timed_out() => Err(error),
        // REST serves the whole read and answers any failure itself.
        Err(_) => Ok(None),
        served => served,
    }
}

/// What a pull-request read selects: the literal and the file scope.
pub(super) struct PrPlan {
    number: String,
    pub(super) needle: Option<std::sync::Arc<super::matcher::Matcher>>,
    pub(super) scope: Option<FileScope>,
    /// `bots:false`: the discussion keeps the entries a person wrote.
    pub(super) humans: bool,
}

impl PrPlan {
    fn new(query: &HistoryItemRequest) -> Result<Self, ProviderError> {
        let number = gh_get_history_item_query::number(query)
            .ok_or_else(|| validation("number is required"))?
            .to_string();
        let scope = FileScope::from_query(query).map_err(|message| validation(&message))?;
        Ok(Self {
            number,
            needle: needle(query),
            scope,
            humans: !gh_get_history_item_query::bots(query),
        })
    }

    /// Whether the discussion sections keep only some entries (a
    /// `matchString`, `bots:false`): each is then scanned from its first
    /// batch, and shaping drops the rest before paging.
    pub(super) fn filters_discussion(&self) -> bool {
        self.needle.is_some() || self.humans
    }

    /// Whether the discussion keeps `entry` ([`super::body_match::keeps`]).
    pub(super) fn keeps(&self, entry: &Value) -> bool {
        super::body_match::keeps(self.needle.as_deref(), self.humans, entry)
    }
    fn file_filter(&self) -> FileFilter<'_> {
        FileFilter {
            needle: self.needle.as_deref(),
            scope: self.scope.as_ref(),
        }
    }
}

/// The PR's commit count when an unfiltered commit list of `query` is past
/// GitHub's [`super::window::PR_COMMIT_LIMIT`]: its pages are then the
/// comparison's ([`compare_commit_page`]). A filtered list (a literal, each
/// commit's files) pages its own way.
pub(super) fn past_commit_cap(
    query: &HistoryItemRequest,
    plan: &PrPlan,
    raw: &Value,
) -> Option<usize> {
    let wants = query.sections();
    let total = raw
        .get("commits")
        .and_then(Value::as_u64)
        .and_then(|total| usize::try_from(total).ok())?;
    (wants.lists_commits()
        && !wants.has(Section::CommitFiles)
        && plan.needle.is_none()
        && total > super::window::PR_COMMIT_LIMIT)
        .then_some(total)
}

/// The commit page `query` names, read from the comparison of the PR's base
/// and head commits (`raw`), on the same page grid.
async fn compare_commit_page(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    raw: &Value,
    context: &RequestContext,
) -> Result<super::window::Loaded, ProviderError> {
    let (Some(base), Some(head)) = (str_at(raw, "/base/sha"), str_at(raw, "/head/sha")) else {
        return Err(validation("the pull request names no base or head commit"));
    };
    let page = gh_get_history_item_query::page(query).unwrap_or(1);
    let per = gh_get_history_item_query::collection_page_size(query).max(1);
    let refs = format!("{base}...{head}");
    let (mut value, link_more) = super::fetch(
        source,
        &[
            "repos",
            gh_get_history_item_query::owner(query),
            gh_get_history_item_query::repo(query),
            "compare",
            &refs,
        ],
        &[("page", page.to_string()), ("per_page", per.to_string())],
        context,
    )
    .await?;
    let total = super::util::usize_at(&value, "/total_commits");
    let items = match value.get_mut("commits").map(Value::take) {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    Ok(super::window::Loaded {
        items,
        state: super::window::WindowState {
            skipped: (page - 1).saturating_mul(per),
            exhausted: !(link_more || page.saturating_mul(per) < total),
            capped: false,
        },
        first: Value::Null,
    })
}
