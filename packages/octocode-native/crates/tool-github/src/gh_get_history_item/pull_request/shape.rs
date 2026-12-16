//! The shaped pull-request row: metadata, body, file, comment, review and
//! commit sections, and the read's own next steps.
use super::PrPlan;
use super::files::{FileOutcome, shape_files_section};
use super::head_sources::head_sources;
use super::load::PrLoads;
use crate::gh_get_history_item::Source;
use crate::gh_get_history_item::axis::Axis;
use crate::gh_get_history_item::body_match::keep_loaded;
use crate::gh_get_history_item::gh_get_history_item_query;
use crate::gh_get_history_item::pr_finish::pr_metadata;
use crate::gh_get_history_item::pr_menu::pr_next_menu;
use crate::gh_get_history_item::pr_sections::{
    CommentSection, shape_pr_comments, shape_pr_commits, shape_pr_reviews,
};
use crate::gh_get_history_item::remaining::BodyWindows;
use crate::gh_get_history_item::sections::Section;
use crate::gh_get_history_item::text::paginate_text;
use crate::gh_get_history_item::util::map_comments;
use crate::gh_get_history_item::util::str_at;
use crate::gh_get_history_item::window::{
    Loaded, PR_COMMIT_LIMIT, page_starting_at, reconcile_collection_total,
};
use crate::gh_get_history_item::{HistoryItemRequest, Sections};
use octocode_github::{ProviderError, RequestContext};
use serde_json::{Map, Value, json};

/// The read's own next steps. A summary offers the PR-read menu; an
/// unfiltered first inventory page offers its review pick (and every patch
/// on a small PR); a filtered inventory or a patch read is a targeted answer
/// and keeps only its continuations.
fn read_menu(
    query: &HistoryItemRequest,
    review: &[String],
    raw: &Value,
    focused: bool,
    file_read: bool,
) -> Option<Value> {
    if !focused {
        return Some(pr_next_menu(query, review, raw));
    }
    let first_inventory = file_read
        && !query.sections().has(Section::Patches)
        && !gh_get_history_item_query::later_page(query)
        && !gh_get_history_item_query::has_file_filter(query);
    if !first_inventory {
        return None;
    }
    let next = pr_next_menu(query, review, raw);
    Some(next).filter(|next| next.as_object().is_some_and(|next| !next.is_empty()))
}

/// A shaped pull-request row and what the response still needs from it.
pub(in crate::gh_get_history_item) struct ShapedPr {
    pub(in crate::gh_get_history_item) row: Value,
    pub(in crate::gh_get_history_item) files: FileOutcome,
    pub(in crate::gh_get_history_item) menu: Option<Value>,
    /// The code the page's anchored review comments discuss, ten ranges a read.
    pub(in crate::gh_get_history_item) comment_reads: Vec<Value>,
    /// What the row's pages leave to read beside its public pages.
    /// Each listed commit's next file page (`continueCommitFiles…`).
    pub(in crate::gh_get_history_item) commit_file_pages: Vec<(String, Value)>,
    /// What a `matchString` dropped of the discussion sections, one
    /// disclosure each.
    pub(in crate::gh_get_history_item) body_drops: Vec<String>,
    /// What the sections leave out by design (reviews folded into their
    /// inline comments), one disclosure each.
    pub(in crate::gh_get_history_item) notes: Vec<String>,
}

/// `query` with the head files its `matchString` hunks widen from, read
/// once ([`head_sources`]) for every shaping of the loaded page, or `query`
/// itself when no patch is widened.
pub(super) async fn widened(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    context: &RequestContext,
    wants: &Sections,
    plan: &PrPlan,
    loads: &PrLoads,
) -> HistoryItemRequest {
    let sources = match &loads.files {
        Some(loaded) if wants.has(Section::Patches) => {
            head_sources(source, query, context, &loads.raw, loaded, plan).await
        }
        _ => None,
    };
    match sources {
        Some(sources) => HistoryItemRequest {
            head_sources: Some(std::sync::Arc::new(sources)),
            ..query.clone()
        },
        None => query.clone(),
    }
}

/// The pull request's row from its loads, under `query` as [`widened`]
/// widened it.
pub(super) async fn shape_pr(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    context: &RequestContext,
    wants: &Sections,
    plan: &PrPlan,
    loads: PrLoads,
) -> Result<ShapedPr, ProviderError> {
    let PrLoads {
        raw,
        files,
        discussion,
        inline,
        reviews,
        commits,
    } = loads;
    let needle = plan.needle.as_deref();
    let mut body_drops = Vec::new();
    let humans = plan.humans;
    let inline = keep_loaded(inline, needle, humans, "review comments", &mut body_drops);
    let discussion = keep_loaded(discussion, needle, humans, "comments", &mut body_drops);
    let reviews = keep_loaded(reviews, needle, humans, "reviews", &mut body_drops);
    let mut row = pr_metadata(&raw, query);
    let mut pagination = Map::new();
    if wants.has(Section::Body) {
        shape_body(
            &mut row,
            &mut pagination,
            &raw,
            query,
            needle,
            &mut body_drops,
        );
    }
    let file_outcome = files.map_or_else(FileOutcome::default, |loaded| {
        shape_files_section(&mut row, &mut pagination, loaded, &raw, query, wants, plan)
    });
    let comment_reads =
        shape_comment_sections(&mut row, &mut pagination, inline, discussion, query);
    let mut review_bodies = BodyWindows::default();
    let mut notes = Vec::new();
    if let Some(loaded) = reviews {
        let folded = shape_pr_reviews(
            &mut row,
            &mut pagination,
            loaded.items,
            loaded.state,
            query,
            &mut review_bodies,
        );
        notes.extend(super::super::pr_sections::folded_reviews_note(folded));
    }
    review_bodies.attach(Axis::ReviewBody, &mut pagination);
    let mut commit_file_pages = Vec::new();
    if let Some(mut loaded) = commits {
        if let Some(needle) =
            needle.filter(|_| !wants.has(Section::CommitFiles) && !wants.lists_files())
        {
            let before = loaded.items.len();
            loaded.items.retain(|item| {
                crate::gh_get_history_item::util::str_at(item, "/commit/message")
                    .is_some_and(|message| needle.matches(message))
            });
            let dropped = before.saturating_sub(loaded.items.len());
            if dropped > 0 {
                let noun = if loaded.state.exhausted {
                    "commits"
                } else {
                    "commits scanned so far"
                };
                body_drops.push(super::super::filter::match_dropped_warning(
                    dropped,
                    before,
                    noun,
                    "commit message",
                ));
            }
        }
        let listed = loaded.state.skipped.saturating_add(loaded.items.len());
        let state = loaded.state;
        commit_file_pages = shape_pr_commits(
            source,
            &mut row,
            &mut pagination,
            loaded.items,
            loaded.state,
            query,
            context,
            &mut body_drops,
        )
        .await?;
        let total = raw
            .get("commits")
            .and_then(Value::as_u64)
            .and_then(|total| usize::try_from(total).ok());
        // Past GitHub's cap the page came from the comparison of the PR's
        // base and head ([`super::past_commit_cap`]): the walk reads on there,
        // and page 1 states the cap and the whole count.
        if let Some(total) = super::past_commit_cap(query, plan, &raw)
            && let Some(page) = pagination.get_mut("commits")
        {
            read_on_through_compare(page, query, &raw, total, &mut body_drops);
            row["commitCount"] = json!(total);
        } else if let Some(page) = pagination.get_mut("commits")
            && reconcile_collection_total(page, state, listed, total, "providerCommitListLimit")
        {
            // The slim section header must keep the authoritative denominator
            // when the provider's returned collection cannot reach it.
            row["commitCount"] = raw["commits"].clone();
        }
    }
    let focused = gh_get_history_item_query::has_sections(query)
        || gh_get_history_item_query::later_page(query);
    let menu = read_menu(
        query,
        &file_outcome.review,
        &raw,
        focused,
        wants.lists_files(),
    );
    if !pagination.is_empty() {
        row["sectionPagination"] = Value::Object(pagination);
    }
    Ok(ShapedPr {
        row,
        files: file_outcome,
        menu,
        comment_reads,
        commit_file_pages,
        body_drops,
        notes,
    })
}

/// The body's verbatim text window on `row` and its page.
fn shape_body(
    row: &mut Value,
    pagination: &mut Map<String, Value>,
    raw: &Value,
    query: &HistoryItemRequest,
    needle: Option<&crate::gh_get_history_item::matcher::Matcher>,
    body_drops: &mut Vec<String>,
) {
    let body = raw.get("body").and_then(Value::as_str).unwrap_or("");
    if let Some(needle) = needle
        && !needle.matches(body)
    {
        body_drops.push(super::super::filter::match_dropped_warning(
            1,
            1,
            "body",
            "body line",
        ));
        return;
    }
    let (view, full_chars) = super::super::body_match::matched_view(body, query);
    let (text, page) = paginate_text(&view, gh_get_history_item_query::char_offset(query), None);
    row["body"] = json!(text);
    if let Some(full) = full_chars {
        row["fullBodyChars"] = json!(full);
    }
    pagination.insert(Axis::Body.key().into(), page);
}

/// The inline review comments (`reviewComments`) and the discussion
/// (`comments`), each one page of its own axis; their cut bodies share the
/// one `commentBody` window. Returns the review comments' code reads.
fn shape_comment_sections(
    row: &mut Value,
    pagination: &mut Map<String, Value>,
    inline: Option<Loaded>,
    discussion: Option<Loaded>,
    query: &HistoryItemRequest,
) -> Vec<Value> {
    let mut bodies = BodyWindows::default();
    let mut reads = Vec::new();
    // The conversation first: it holds why a change was made, and an inline
    // review's many comments would otherwise fill the first parts before it.
    for (section, loaded) in [
        (CommentSection::Discussion, discussion),
        (CommentSection::ReviewInline, inline),
    ] {
        let Some(loaded) = loaded else { continue };
        reads.extend(shape_pr_comments(
            row,
            pagination,
            section,
            map_comments(loaded.items),
            loaded.state,
            query,
            &mut bodies,
        ));
    }
    bodies.attach(Axis::CommentBody, pagination);
    reads
}

/// A commit page of a pull request past GitHub's [`PR_COMMIT_LIMIT`], read
/// from the comparison of its base and head commits: its block counts all
/// `total` commits, and the page after it is that comparison's next page on
/// the same grid ([`page_starting_at`]). The first page states the cap once.
fn read_on_through_compare(
    page: &mut Value,
    query: &HistoryItemRequest,
    raw: &Value,
    total: usize,
    warnings: &mut Vec<String>,
) {
    let at = |key: &str| octocode_engine::num::saturating_usize(page[key].as_u64().unwrap_or(0));
    let (offset, length) = (at("offset"), at("length"));
    let end = offset + length;
    let (base, head) = (str_at(raw, "/base/sha"), str_at(raw, "/head/sha"));
    let walk = base
        .zip(head)
        .filter(|_| end < total)
        .and_then(|(base, head)| {
            let per = gh_get_history_item_query::collection_page_size(query).max(1);
            let (next, size) = page_starting_at(end, per);
            crate::gh_get_history_item::pr_menu::continuation(json!({
                "operation": "compare",
                "owner": gh_get_history_item_query::owner(query),
                "repo": gh_get_history_item_query::repo(query),
                "baseRef": base,
                "headRef": head,
                "sections": ["commits"],
                "page": next,
                "pageSize": size,
            }))
        });
    let mut rebuilt =
        octocode_runtime_base::response::pages::PageFacts::open(offset, length, walk.is_some())
            .with_total(total)
            .to_value();
    rebuilt["countScope"] = json!("complete");
    if let Some(walk) = walk {
        rebuilt["next"]["nextPage"] = walk.build();
    }
    *page = rebuilt;
    if offset == 0 {
        warnings.push(format!(
            "GitHub lists at most {PR_COMMIT_LIMIT} of a pull request's commits; this one has {total}: they are read from the comparison of baseCommitSha...headCommitSha, which lists every one."
        ));
    }
}
