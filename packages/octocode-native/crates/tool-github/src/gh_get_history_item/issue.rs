//! `operation: "issue"`: issue metadata, body window, and one page of
//! discussion comments.
use super::axis::Axis;
use super::promotion::promote_issue_continuations;
use super::remaining::Remainder;
use super::text::paginate_text;
use super::util::{str_at, string};
use super::{HistoryItemRequest, fetch, validation};
use crate::gh_get_history_item::Source;
use crate::gh_get_history_item::gh_get_history_item_query;
use crate::gh_get_history_item::sections::Section;
use crate::gh_shared::dates::{utc_date, utc_value};
use octocode_github::{ProviderError, ProviderErrorKind, ProviderErrorReason, RequestContext};
use octocode_runtime_base::response::result::ToolData;
use serde_json::{Map, Value, json};

mod closing;
mod comments;

#[cfg(test)]
pub(super) use closing::{CLOSING_FIRST_DOCUMENT, CLOSING_REFERENCES_DOCUMENT};
use closing::{ClosingReferences, attach_fix_leads, closing_pull_requests};
use comments::{CommentPage, comment_batch, first_comment_batch, load_comments};

/// A pull-request read that 404ed: when the number is an issue, say so with
/// a typed reason (the caller offers the issue read); otherwise keep the
/// original not-found.
pub(super) async fn name_issue_number(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    context: &RequestContext,
    not_found: ProviderError,
) -> ProviderError {
    let Some(number) = gh_get_history_item_query::number(query).map(|number| number.to_string())
    else {
        return not_found;
    };
    let issue_path = [
        "repos",
        gh_get_history_item_query::owner(query),
        gh_get_history_item_query::repo(query),
        "issues",
        &number,
    ];
    match fetch(source, &issue_path, &[], context).await {
        Ok((raw, _)) if raw.get("pull_request").is_none_or(Value::is_null) => {
            let mut error = ProviderError::new(
                ProviderErrorKind::NotFound,
                format!("#{number} is an issue, not a pull request"),
            )
            .with_reason(ProviderErrorReason::PullRequestIsIssue);
            error.status = not_found.status;
            error
        }
        _ => not_found,
    }
}

pub(super) async fn issue(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    context: &RequestContext,
) -> Result<ToolData, ProviderError> {
    let number = gh_get_history_item_query::number(query)
        .ok_or_else(|| validation("number is required"))?
        .to_string();
    let issue_path = [
        "repos",
        gh_get_history_item_query::owner(query),
        gh_get_history_item_query::repo(query),
        "issues",
        &number,
    ];
    // The closing PRs load beside the issue on its first window, which
    // states their bound once; later windows list no `closedBy`.
    let first_window = gh_get_history_item_query::page(query).unwrap_or(1) <= 1
        && gh_get_history_item_query::char_offset(query).is_none_or(|offset| offset == 0);
    // The discussion's first comment batch depends only on the page asked
    // for, so it loads beside the issue too (wasted only when the number
    // names a pull request).
    // A `matchString` or `bots:false` scans every batch instead ([`load_comments`]).
    let first_batch = query
        .sections()
        .has(Section::Comments)
        .then(|| first_comment_batch(query))
        .flatten()
        .filter(|_| query.matcher.is_none() && gh_get_history_item_query::bots(query));
    let (fetched, closed_by, prefetched) = tokio::join!(
        fetch(source, &issue_path, &[], context),
        async {
            if first_window {
                closing_pull_requests(source, query, context).await
            } else {
                None
            }
        },
        async {
            match first_batch {
                Some(batch) => Some(comment_batch(source, &issue_path, batch, context).await),
                None => None,
            }
        }
    );
    let (raw, _) = fetched?;
    // The number names a pull request: not found as an issue, typed like a
    // pull-request read of an issue number ([`name_issue_number`]).
    if raw.get("pull_request").is_some_and(|v| !v.is_null()) {
        return Err(ProviderError::new(
            ProviderErrorKind::NotFound,
            format!("#{number} is a pull request, not an issue"),
        )
        .with_reason(ProviderErrorReason::IssueIsPullRequest));
    }
    // A summary (no section named) previews the body; a section read shows
    // what it names.
    let sections = query.sections();
    let want_body = sections.is_empty() || sections.has(Section::Body);
    let want_comments = sections.has(Section::Comments);
    // A comment-body hop (`offset` > 0 with the discussion) continues the
    // comment bodies of its first window: the issue body is not shown again
    // (its own body page reads it at its own offset).
    let comment_hop = want_comments
        && gh_get_history_item_query::char_offset(query).is_some_and(|offset| offset > 0);
    // A later comment page continues a read whose first page named the
    // issue; a section read's sections carry its evidence: the first page
    // names the issue (number, title, author, state), a later page restates
    // only the number and state (the summary owns the rest).
    let later_page = gh_get_history_item_query::page(query).unwrap_or(1) > 1;
    let slim = later_page || gh_get_history_item_query::has_sections(query);
    // A first comment page counts every comment, across all its pages.
    let counts_comments = want_comments && !later_page && !comment_hop;
    let mut row = issue_header(&raw);
    if slim && let Some(fields) = row.as_object_mut() {
        fields.retain(|key, _| {
            key == "number"
                || key == "state"
                || (first_window && (key == "title" || key == "author"))
                || (counts_comments && key == "commentsCount")
        });
    }
    let body_view = want_body.then(|| str_at(&raw, "/body").unwrap_or(""));
    let mut pages = Map::new();
    let mut warnings = Vec::new();
    // A summary previews the body, as a pull request's does; the body read
    // (`sections:["body"]`) holds it whole.
    let summary = sections.is_empty();
    if summary {
        // An empty body previews nothing: the null is removed with the row's.
        let preview = body_view.and_then(super::pr_finish::body_preview);
        row["bodyPreview"] = json!(preview);
    } else if let Some(body_view) = body_view.filter(|_| !comment_hop) {
        warnings.extend(body_window(&mut row, &mut pages, body_view, query));
        if row.get("body").is_some() {
            super::source::carry_body_note(&raw, &mut row);
        }
    }
    let closed = raw.get("state").and_then(Value::as_str) == Some("closed");
    let closed_by = closed_by.map(|references| references.closers(closed));
    let reply = IssueReply {
        query,
        row,
        pages,
        warnings,
        closed_by: closed_by.as_ref(),
        closed,
        first_window,
        closing_unread: (first_window && closed_by.is_none()).then(|| {
            format!(
                "closedBy and stateEvents unread ({}): linked pull requests are not shown.",
                crate::gh_shared::history::unread_because(context)
            )
        }),
    };
    if !want_comments {
        return Ok(ToolData::from(reply.with(None)));
    }
    let total = raw.get("comments").and_then(Value::as_u64);
    let discussion =
        load_comments(source, query, context, (&issue_path, total), prefetched).await?;
    // What the reply publishes beside the comments of a page: everything it
    // states with `page`, whose list is still empty.
    let beside = |page: CommentPage| {
        let mut reply = reply.clone();
        reply.row["comments"] = json!([]);
        super::published_chars(query, &reply.with(Some(page)))
    };
    let page = discussion.page(query, beside);
    let mut reply = reply;
    // The discussion the caller asked for is always stated: an empty list
    // says zero. A body hop lists only the bodies it continues.
    if !comment_hop {
        reply.row["comments"] = json!([]);
    }
    Ok(ToolData::from(reply.with(Some(page))))
}

/// An issue read's reply before its comments: the row (header and body
/// window), and what rides the read beside it.
#[derive(Clone)]
struct IssueReply<'a> {
    query: &'a HistoryItemRequest,
    row: Value,
    /// The row's `sectionPagination`.
    pages: Map<String, Value>,
    /// What a `matchString` or `bots:false` left out, counted.
    warnings: Vec<String>,
    /// What closed the issue; read on its first window alone.
    closed_by: Option<&'a ClosingReferences>,
    closed: bool,
    first_window: bool,
    /// Why a first window states nothing of what closed the issue: without
    /// it, the missing fields read as "nothing closes this".
    closing_unread: Option<String>,
}

impl IssueReply<'_> {
    /// The whole reply with `page` of the discussion: its comments and page
    /// blocks, what closed the issue, the continuations, the warnings and
    /// the fix leads.
    fn with(self, page: Option<CommentPage>) -> Value {
        let Self {
            query,
            mut row,
            mut pages,
            mut warnings,
            closed_by,
            closed,
            first_window,
            closing_unread,
        } = self;
        let mut remainder = Remainder::default();
        if let Some(mut page) = page {
            warnings.extend(page.dropped.take());
            page.attach(&mut row, &mut pages, &mut remainder);
        }
        if !pages.is_empty() {
            row["sectionPagination"] = Value::Object(pages);
        }
        if let Some(references) = closed_by {
            let closers = references.rows();
            if !closers.is_empty() {
                row["closedBy"] = Value::Array(closers);
            }
            if let Some(events) = references.state_events() {
                row["stateEvents"] = events;
            }
            warnings.extend(references.linked_note(closed));
        }
        let mut out = json!({"issues":[row]});
        // What the literal dropped is counted; the row is evidence, so it
        // offers no read without the literal.
        warnings.extend(closing_unread);
        octocode_runtime_base::response::paging::push_warnings(&mut out, warnings);
        promote_issue_continuations(&mut out, query, &remainder);
        if let Some(references) = closed_by {
            if let Some(total) = references.bounded_total {
                mark_bounded_closing(&mut out, references.listed, total);
            }
            // A closer GitHub withheld from the token: no read lifts it.
            let withheld = references.withheld_warnings();
            if !withheld.is_empty() {
                octocode_runtime_base::response::paging::terminal_limit(
                    &mut out,
                    octocode_runtime_base::response::paging::PartialReason::ProviderIncompleteResults,
                    &withheld,
                );
            }
            if let Some(bound) = references.events_bound() {
                octocode_runtime_base::response::paging::push_warnings(&mut out, [bound]);
            }
        }
        if first_window {
            attach_fix_leads(&mut out, query, closed_by, closed);
        }
        out
    }
}

/// The issue body window at the call's offset on `row`, its page on `pages`
/// when the read pages it; a `matchString` the body lacks leaves it out and returns
/// the warning that says so.
fn body_window(
    row: &mut Value,
    pages: &mut Map<String, Value>,
    body_view: &str,
    query: &HistoryItemRequest,
) -> Option<String> {
    let offset = gh_get_history_item_query::char_offset(query);
    if let Some(needle) = query.matcher.as_deref()
        && !needle.matches(body_view)
    {
        return Some(super::filter::match_dropped_warning(
            1,
            1,
            "body",
            "body line",
        ));
    }
    let (matched, full_chars) = super::body_match::matched_view(body_view, query);
    let (body, page) = paginate_text(&matched, offset, None);
    row["body"] = json!(body);
    if let Some(full) = full_chars {
        row["fullBodyChars"] = json!(full);
    }
    if offset.is_some() || page["hasMore"] == true {
        pages.insert(Axis::Body.key().into(), page);
    }
    None
}

/// The issue's identity and decision facts: number, title, state, author,
/// labels (when any), creation, the discussion's size, the last update of
/// an open issue, the close date, and why a closed issue closed.
fn issue_header(raw: &Value) -> Value {
    let closed = str_at(raw, "/state") == Some("closed");
    json!({
        "number":raw["number"],"title":string(raw.get("title")),
        "state":str_at(raw,"/state").unwrap_or("open"),"author":str_at(raw,"/user/login").unwrap_or("unknown"),
        // Labels only when there are any.
        "labels":Some(raw.get("labels").and_then(Value::as_array).into_iter().flatten().filter_map(|v|str_at(v,"/name").map(str::to_owned)).collect::<Vec<_>>()).filter(|labels| !labels.is_empty()),
        "createdAt":utc_date(str_at(raw,"/created_at")),
        // The discussion's size, so the caller can choose to read it.
        "commentsCount":super::util::nonzero(raw.get("comments")),
        // Only an open issue's last update says whether it is still moving.
        "updatedAt":(str_at(raw,"/state").unwrap_or("open") == "open").then(|| utc_date(str_at(raw,"/updated_at"))),
        "closedAt":utc_value(raw.get("closed_at")),
        // GitHub's own reason (REST `state_reason`: completed, not_planned,
        // duplicate), so it needs no GraphQL.
        "stateReason":closed.then(|| str_at(raw, "/state_reason")).flatten()
    })
}

/// The closing-reference set ends at a bound: no cursor continues it, so a
/// linked pull request may be missing from the ones named.
fn mark_bounded_closing(out: &mut Value, listed: usize, total: u64) {
    octocode_runtime_base::response::paging::terminal_limit(
        out,
        octocode_runtime_base::response::paging::PartialReason::ClosingReferenceLimit,
        &[format!(
            "{listed} of {total} pull requests linked to this issue were read: the others are missing here."
        )],
    );
}
