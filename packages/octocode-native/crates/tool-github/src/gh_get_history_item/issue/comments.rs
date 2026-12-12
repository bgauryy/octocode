//! One page of an issue's discussion comments, each body windowed, sized
//! to the response page.
use crate::gh_get_history_item::Source;
use crate::gh_get_history_item::axis::Axis;
use crate::gh_get_history_item::body_match::{Kept, humans_only, keeps};
use crate::gh_get_history_item::gh_get_history_item_query;
use crate::gh_get_history_item::remaining::{BodyWindows, Remainder};
use crate::gh_get_history_item::text::{delivered_earlier, shape_comment};
use crate::gh_get_history_item::util::{array, map_comments};
use crate::gh_get_history_item::window::{
    MAX_COLLECTION_BATCHES, WindowSpec, auto_page, load_window, page_starting_at_after,
};
use crate::gh_get_history_item::{DEFAULT_PAGE_SIZE, HistoryItemRequest, fetch};
use octocode_engine::num::saturating_usize;
use octocode_github::{MAX_PER_PAGE, ProviderError, RequestContext};
use octocode_runtime_base::response::pages::PageFacts;
use serde_json::{Map, Value, json};

/// One page of an issue's discussion comments.
pub(super) struct CommentPage {
    comments: Vec<Value>,
    /// The page object (`hasMore`, `nextPage`).
    pagination: Value,
    /// The page's comment-body windows.
    bodies: BodyWindows,
    /// The private `pageSize` that resumes at the first unshown
    /// comment ([`page_starting_at_after`]).
    resume_size: Option<usize>,
    /// The discussion's size: GitHub's count, or with a `matchString` the
    /// matching comments once the scan has listed them all.
    total: Option<u64>,
    /// What a `matchString` or `bots:false` left out of a first page,
    /// disclosed once.
    pub(super) dropped: Option<String>,
    /// Where the page starts in the discussion, and how many of its
    /// comments it shows.
    shown: (usize, usize),
}

impl CommentPage {
    /// The comment page on `row` and its page facts. The provider comments
    /// after this page (its pages do not tile `page × pageSize`) stay on
    /// `rest`.
    pub(super) fn attach(
        self,
        row: &mut Value,
        pagination: &mut Map<String, Value>,
        remainder: &mut Remainder,
    ) {
        // GitHub's order: the timeline is evidence, and `bot` marks the
        // comments a reader may filter.
        if !self.comments.is_empty() {
            row["comments"] = Value::Array(self.comments);
        }
        let mut comments = self.pagination;
        comments["total"] = json!(self.total);
        if let Some(size) = self.resume_size {
            remainder.resume_page_size(size);
        }
        remainder.pin_comments(self.shown);
        pagination.insert(Axis::Comments.key().into(), comments);
        self.bodies.attach(Axis::CommentBody, pagination);
    }
}

/// Where a call's comment page sits in the discussion, read from the private
/// `page` and `pageSize`.
struct Place {
    page: usize,
    /// Comments per page of the grid that places the page. It never caps the
    /// page: how many comments one shows is the response budget's call.
    grid: usize,
    /// The comments a body hop continues ([`Remainder::pin_comments`]).
    pinned: Option<usize>,
}

impl Place {
    /// A comment page starts at comment `(page − 1) × pageSize`. A body hop
    /// (`offset` > 0) continues exactly the comments its first window
    /// showed, and cannot size that page again: the window may have stated
    /// what closed the issue, or shared the reply with other rows. Its
    /// `page` is the first of those comments and its `pageSize` their count.
    fn of(query: &HistoryItemRequest) -> Self {
        let page = gh_get_history_item_query::page(query).unwrap_or(1);
        let size = gh_get_history_item_query::page_size(query);
        let hop = gh_get_history_item_query::char_offset(query).is_some_and(|offset| offset > 0);
        match size {
            Some(count) if hop => Self {
                page,
                grid: 1,
                pinned: Some(count),
            },
            _ => Self {
                page,
                grid: size.unwrap_or(DEFAULT_PAGE_SIZE).max(1),
                pinned: None,
            },
        }
    }

    /// The comments before the page.
    fn start(&self) -> usize {
        self.page.saturating_sub(1) * self.grid
    }
}

/// The provider batch (of [`MAX_PER_PAGE`] comments) a comment page starts
/// in; `None` for page 0, which reads no comments.
pub(super) fn first_comment_batch(query: &HistoryItemRequest) -> Option<usize> {
    let place = Place::of(query);
    (place.page > 0).then(|| place.start() / MAX_PER_PAGE + 1)
}

/// One provider batch of the issue's discussion comments.
pub(super) async fn comment_batch(
    source: &Source<'_>,
    issue_path: &[&str],
    batch: usize,
    context: &RequestContext,
) -> Result<(Value, bool), ProviderError> {
    fetch(
        source,
        &[issue_path, &["comments"]].concat(),
        &[
            ("per_page", MAX_PER_PAGE.to_string()),
            ("page", batch.to_string()),
        ],
        context,
    )
    .await
}

/// The discussion's comments from the page's first on, read from GitHub.
pub(super) struct Discussion {
    /// The comment rows from the page's start on.
    comments: Vec<Value>,
    /// Where the page starts in the discussion.
    start: usize,
    /// GitHub holds comments after the ones read.
    provider_more: bool,
    total: Option<u64>,
    dropped: Option<String>,
}

/// The comments a page of the discussion may show ([`Place`]), read from at
/// most two provider batches, or with a `matchString` or `bots:false` from as
/// many as hold the page; beside the issue's path, GitHub's count of its
/// comments.
pub(super) async fn load_comments(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    context: &RequestContext,
    (issue_path, stated_total): (&[&str], Option<u64>),
    mut prefetched: Option<Result<(Value, bool), ProviderError>>,
) -> Result<Discussion, ProviderError> {
    let place = Place::of(query);
    let start = place.start();
    let mut raw_comments = Vec::new();
    let mut provider_more = false;
    let mut total = stated_total;
    let mut dropped = None;
    let needle = query.matcher.as_deref();
    let humans = !gh_get_history_item_query::bots(query);
    if needle.is_some() || humans {
        // A `matchString` keeps the comments whose body holds it, and
        // `bots:false` those a person wrote: the kept ones lie anywhere, so
        // the scan reads the batches from the first, in concurrent waves,
        // until the page's are in.
        let spec = WindowSpec {
            batch_size: MAX_PER_PAGE,
            max_batches: MAX_COLLECTION_BATCHES,
            // Everything up to the page, and a whole default page of it.
            page: 1,
            page_size: start + place.grid.max(DEFAULT_PAGE_SIZE),
            filtered: true,
            provider_total: stated_total.map(saturating_usize),
            prefetched: None,
        };
        let path = [issue_path, &["comments"]].concat();
        let loaded = load_window(
            source,
            &path,
            spec,
            |comment| keeps(needle, humans, comment),
            context,
        )
        .await?;
        let mut left_out = Vec::new();
        let people = humans_only(
            loaded.items,
            humans,
            loaded.state.exhausted,
            "comments",
            &mut left_out,
        );
        let kept = Kept::of(people, needle, loaded.state.exhausted);
        // The disclosure and the total state the list the page walks.
        left_out.extend(kept.warning("comments"));
        dropped = (!left_out.is_empty() && start == 0).then(|| left_out.join(" "));
        total = kept.exhausted.then_some(kept.entries.len() as u64);
        provider_more = !kept.exhausted;
        raw_comments = kept.entries.into_iter().skip(start).collect();
    } else if let Some(first) = first_comment_batch(query) {
        let mut skip = start % MAX_PER_PAGE;
        for batch in (first..).take(2) {
            let (value, more) = match prefetched.take() {
                Some(loaded) => loaded?,
                None => comment_batch(source, issue_path, batch, context).await?,
            };
            raw_comments.extend(array(value).into_iter().skip(skip));
            provider_more = more;
            if !more || raw_comments.len() >= MAX_PER_PAGE {
                break;
            }
            skip = 0;
        }
    }
    Ok(Discussion {
        comments: map_comments(raw_comments),
        start,
        provider_more,
        total,
        dropped,
    })
}

impl Discussion {
    /// One page of the discussion, each body windowed: the comments that
    /// fill what the rest of the reply leaves of the response page, so one
    /// comment page is one reply. `beside` measures that rest: the response
    /// chars the reply publishes around a page whose list is empty. The
    /// saved `pageSize` places the page and never caps it, so a page after a
    /// short one still fills the reply. The page resumes at its first
    /// unshown comment through a private `page`/`pageSize` pair that starts
    /// there: the saved `pageSize` when it does, else the widest grid that
    /// does with a later page number ([`page_starting_at_after`]), so the
    /// public continuation carries only its opaque cursor and page numbers
    /// only climb.
    pub(super) fn page(
        self,
        query: &HistoryItemRequest,
        beside: impl Fn(CommentPage) -> usize,
    ) -> CommentPage {
        let consumed = match Place::of(query).pinned {
            Some(count) => count.min(self.comments.len()),
            None => self.fitting(query, beside),
        };
        let offset = gh_get_history_item_query::char_offset(query);
        // The page's bodies at the call's offset. A continuation lists only
        // the bodies it continues: a body an earlier window delivered whole
        // is not repeated as an empty row.
        let mut bodies = BodyWindows::default();
        let comments = self.comments[..consumed]
            .iter()
            .filter_map(|comment| {
                let (shaped, page) = shape_comment(comment, offset, query, &mut bodies);
                (!delivered_earlier(offset, &page)).then_some(shaped)
            })
            .collect();
        let more = consumed < self.comments.len() || self.provider_more;
        self.showing(query, consumed, more, comments, bodies)
    }

    /// How many of the comments fit the reply beside everything else it
    /// publishes; at least the first one.
    fn fitting(&self, query: &HistoryItemRequest, beside: impl Fn(CommentPage) -> usize) -> usize {
        let share = auto_page(query.auto_page_chars);
        // A page at its largest: more comments follow it.
        let room = |cut: &BodyWindows| {
            share.saturating_sub(beside(self.showing(
                query,
                1,
                true,
                Vec::new(),
                cut.clone(),
            )))
        };
        let mut cut = BodyWindows::default();
        let (mut budget, mut used) = (room(&cut), 0usize);
        for (consumed, comment) in self.comments.iter().enumerate() {
            let (first, window) = shape_comment(comment, None, query, &mut cut);
            // The page states the window of its cut bodies once.
            if window["hasMore"] == true || window["oversized"] == true {
                budget = room(&cut);
            }
            used += octocode_engine::json_size::utf16_units(&first).unwrap_or(0) + 1;
            if consumed > 0 && (used > budget || consumed >= MAX_PER_PAGE) {
                return consumed;
            }
        }
        self.comments.len()
    }

    /// The page that shows `comments`, the bodies cut at `bodies`, of the
    /// `consumed` comments from its start; `more` follow them.
    fn showing(
        &self,
        query: &HistoryItemRequest,
        consumed: usize,
        more: bool,
        comments: Vec<Value>,
        bodies: BodyWindows,
    ) -> CommentPage {
        let place = Place::of(query);
        // A page past the discussion's last is the shared out-of-range
        // outcome: its block states the discussion's size on the page grid
        // it was asked on.
        let past_end = (consumed == 0 && !more)
            .then(|| self.total.and_then(|total| usize::try_from(total).ok()))
            .flatten()
            .map(|total| PageFacts::nth(place.page, place.grid, total))
            .filter(|facts| facts.is_past_end());
        let mut pagination = past_end
            .unwrap_or_else(|| PageFacts::open(self.start, consumed, more))
            .to_value();
        let mut resume_size = None;
        if more {
            let next = self.start + consumed;
            // The next page and the page size that places it (`nextPage`
            // alone under another size would land on other comments); the
            // size rides the continuation only, as the block describes the
            // page shown.
            let (page, size) = if next.is_multiple_of(place.grid) {
                (next / place.grid + 1, place.grid)
            } else {
                page_starting_at_after(next, MAX_PER_PAGE, place.page)
            };
            pagination["nextPage"] = json!(page);
            resume_size = Some(size);
        }
        CommentPage {
            comments,
            pagination,
            bodies,
            resume_size,
            total: self.total,
            dropped: self.dropped.clone(),
            shown: (self.start, consumed),
        }
    }
}
