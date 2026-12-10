//! Where a repository page leads: archived rows, the rest of a search past
//! GitHub's 1,000-result window, a broadened empty search.
use super::{FILTERS, GhSearchRepoQuery};
use crate::qualifier_keywords::{Qualifier, qualifier};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::broaden::{
    Broaden, PHRASE_WORDS_HINT, broaden, set_broadened, set_no_broader,
};
use octocode_runtime_base::response::result::{Continuation, ToolData, query_row};
use serde_json::{Value, json};

/// The search a lead copies, from its first page: defaults and the brief
/// stay out of the copied call.
pub(super) fn copied_search(query: &GhSearchRepoQuery) -> Value {
    query_row(query, &["rowOffset"])
}

/// The same search with archived repositories included, from its first page.
pub(super) fn include_archived(query: &GhSearchRepoQuery) -> Value {
    let mut row = copied_search(query);
    row["filters"]["archive"] = json!("include");
    Continuation::related(ToolId::GhSearchRepo, row).build()
}

/// An empty search, broadened ([`broaden`]): one variant per set filter,
/// then one per dropped keyword; a lone keyword of an `owner` search drops
/// to that owner's repositories (of an `owner`+`repo` search, to that
/// repository's own row). A variant without any keyword and without an
/// owner keeps nothing of what was asked (every Rust repository), so none
/// is offered.
pub(super) fn broaden_search(query: &GhSearchRepoQuery) -> Option<Value> {
    let mut lead = broaden(
        ToolId::GhSearchRepo,
        &copied_search(query),
        &Broaden {
            strip: &[],
            groups: FILTERS,
            split_lone_keyword: false,
            loosen_phrase: true,
        },
        octocode_runtime_base::response::result::rows_per_call(ToolId::GhSearchRepo),
    )?;
    let variants = lead.pointer_mut("/input/queries")?.as_array_mut()?;
    variants.retain(|variant| variant.get("keywords").is_some() || variant.get("owner").is_some());
    (!variants.is_empty()).then_some(lead)
}

/// When GitHub's first repositories were created (October 2007): no
/// repository is older, so a creation-date split weighs its lower half from
/// here (that half itself stays open below).
const FIRST_REPOSITORY_SECS: i64 = 1_191_196_800;

/// The route [`split_by_count`] adds to the provider-cap warning.
const SPLIT_ROUTE: &str = "next.split reaches the rest.";

/// Creation dates one GraphQL request counts the search's matches at: each
/// is one aliased `search` the request answers for one point of GraphQL
/// quota.
const PROBES: usize = 16;

/// The shared provider-cap warning (`gh_shared::search`): the match count
/// and the reachable window, the sentence the split's route joins.
fn is_cap_warning(warning: &Value) -> bool {
    warning
        .as_str()
        .is_some_and(|w| w.starts_with("GitHub matched ") && w.ends_with(" are reachable."))
}

/// The search's own creation bounds in whole seconds: its `createdAt`, else
/// GitHub's first repository and `now_secs`.
fn created_bounds(query: &GhSearchRepoQuery, now_secs: i64) -> (i64, i64) {
    let created = super::access::filters(query).and_then(|filters| filters.created_at.as_ref());
    let secs = |bound: Option<&str>| {
        bound
            .and_then(octocode_runtime_base::civil_date::parse_rfc3339)
            .map(|(secs, _)| secs)
    };
    let low = secs(created.and_then(|range| range.from.as_deref().map(String::as_str)))
        .unwrap_or(FIRST_REPOSITORY_SECS);
    let high =
        secs(created.and_then(|range| range.to.as_deref().map(String::as_str))).unwrap_or(now_secs);
    (low, high)
}

/// The newest creation moment a split counts up to, for a call at
/// `now_secs`: `now_secs` rounded up to the next whole search window
/// ([`octocode_github::SEARCH_REUSE_WINDOW`]). Nothing is created after now,
/// so every count up to it is the count up to now, and the last part has no
/// upper bound; the split's counts are then the same searches for a whole
/// window, so a repeat inside it reuses them as it reuses the page.
pub(super) fn split_moment(now_secs: i64) -> i64 {
    let window = i64::try_from(octocode_github::SEARCH_REUSE_WINDOW.as_secs())
        .unwrap_or(i64::MAX)
        .max(1);
    match now_secs.rem_euclid(window) {
        0 => now_secs,
        past => now_secs.saturating_add(window - past),
    }
}

/// The search with its creation range set to `from..=to` (`None` keeps
/// that end as the search has it).
fn created_within(query: &GhSearchRepoQuery, from: Option<i64>, to: Option<i64>) -> Value {
    let mut row = copied_search(query);
    for (bound, secs) in [("from", from), ("to", to)] {
        if let Some(secs) = secs {
            row["filters"]["createdAt"][bound] =
                json!(octocode_runtime_base::civil_date::iso8601_secs(secs));
        }
    }
    row
}

/// A search past GitHub's 1,000-result window, split by creation date into
/// parts by count: each part within the window when one call's batch of
/// searches can hold them all, so each lists every one of its matches; past
/// that, parts of whole windows ([`Split::unit`]), each of which offers its
/// own split into parts that fit. The parts are disjoint at whole seconds inside
/// the search's own creation range and together hold every match. The counts
/// come from `count` (the matches created at or before each probe date,
/// `None` where unknown), probed across the range, then evenly inside each
/// span too full to cut while that shrinks the largest part. Without counts the
/// range splits at its middle. `None` for a listing, or a range of one second.
pub(super) async fn split_by_count<F, Fut>(
    query: &GhSearchRepoQuery,
    matched: usize,
    now_secs: i64,
    mut count: F,
) -> Option<Value>
where
    F: FnMut(Vec<String>) -> Fut,
    Fut: std::future::Future<Output = Vec<Option<usize>>>,
{
    let GhSearchRepoQuery::Search(_) = query else {
        return None;
    };
    let (low, high) = created_bounds(query, now_secs);
    if high.saturating_sub(low) < 1 {
        return None;
    }
    let split = Split {
        total: matched,
        cap: octocode_github::SEARCH_RESULT_CAP,
        batch: octocode_runtime_base::response::result::rows_per_call(ToolId::GhSearchRepo).max(2),
    };
    // (secs, matches created at or before secs): the range's ends first.
    let mut samples = vec![(low - 1, 0), (high, matched)];
    let mut probe = |points: Vec<i64>| {
        let terms = points
            .iter()
            .map(|at| {
                serde_json::from_value::<GhSearchRepoQuery>(created_within(query, None, Some(*at)))
                    .map(|probe| super::query::repositories(&probe))
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>();
        let asked = count(terms);
        async move {
            asked
                .await
                .into_iter()
                .zip(points)
                .filter_map(|(found, at)| found.map(|found| (at, found.min(matched))))
                .collect::<Vec<_>>()
        }
    };
    samples.extend(probe(spread(low, high, PROBES)).await);
    samples.sort_unstable();
    let mut cuts = split.cuts(&samples);
    // A span too full to cut is probed again, evenly inside, while that
    // shrinks the largest part: each round is one request.
    let mut largest = split.largest(&cuts, &samples);
    // No count came back (no GraphQL): nothing to refine.
    let counted = samples.len() > 2;
    while counted && largest > split.unit() {
        let full = split.too_full(&samples);
        if full.is_empty() {
            break;
        }
        let each = (PROBES / full.len()).max(1);
        let inside = full
            .into_iter()
            .flat_map(|(from, to)| evenly(from, to, each))
            .collect::<Vec<_>>();
        samples.extend(probe(inside).await);
        samples.sort_unstable();
        samples.dedup_by_key(|(at, _)| *at);
        let finer = split.cuts(&samples);
        let smaller = split.largest(&finer, &samples);
        if smaller >= largest {
            break;
        }
        (cuts, largest) = (finer, smaller);
    }
    // No count to cut at: the middle of the range.
    if cuts.is_empty() {
        cuts.push(low + (high - low) / 2);
    }
    // The first part keeps the search's own lower bound and the last its
    // upper one (or none: repositories created from now on fall in it).
    let mut rows = Vec::with_capacity(cuts.len() + 1);
    let mut start = None;
    for cut in &cuts {
        rows.push(created_within(query, start, Some(*cut)));
        start = Some(cut + 1);
    }
    rows.push(created_within(query, start, None));
    Some(
        octocode_runtime_base::response::result::Continuation::continued_input(
            ToolId::GhSearchRepo,
            json!({ "queries": rows }),
        )
        .build(),
    )
}

/// How a search's `total` matches split: at most `batch` parts (one call's
/// searches), each within `cap` (GitHub's window) when the batch holds them
/// all, else each a whole number of windows ([`Split::unit`]).
struct Split {
    total: usize,
    cap: usize,
    batch: usize,
}

impl Split {
    /// The most matches a part holds: the window, or the fewest whole
    /// windows that lets one batch hold every match, so a part past the
    /// window splits again into parts that each fit it.
    fn unit(&self) -> usize {
        self.cap
            * self
                .total
                .div_ceil(self.batch.saturating_mul(self.cap).max(1))
                .max(1)
    }

    /// The cut dates (inclusive ends of every part but the last) at sampled
    /// `(secs, count)` points: from the start, each at the furthest sample
    /// whose part stays within [`Self::unit`]; where that takes more parts
    /// than one batch, at the samples nearest each whole unit.
    fn cuts(&self, samples: &[(i64, usize)]) -> Vec<i64> {
        let unit = self.unit();
        let within = self.within(samples, unit);
        if within.len() < self.batch {
            return within;
        }
        self.shares(samples, unit)
    }

    /// Cuts from the start, each at the furthest sample whose part stays
    /// within `unit` (or, where none does, the next sample).
    fn within(&self, samples: &[(i64, usize)], unit: usize) -> Vec<i64> {
        let mut cuts = Vec::new();
        let mut before = 0;
        while self.total.saturating_sub(before) > unit {
            let inner = samples
                .iter()
                .filter(|(_, count)| *count > before && *count < self.total);
            let Some(&(at, count)) = inner
                .clone()
                .rfind(|(_, count)| *count <= before + unit)
                .or_else(|| inner.clone().next())
            else {
                break;
            };
            cuts.push(at);
            before = count;
        }
        cuts
    }

    /// Up to `batch - 1` cuts at the samples nearest each whole `unit` of
    /// matches, each past the one before, so no part is empty.
    fn shares(&self, samples: &[(i64, usize)], unit: usize) -> Vec<i64> {
        let mut cuts: Vec<(i64, usize)> = Vec::new();
        let mut share = unit;
        while share < self.total && cuts.len() + 1 < self.batch {
            let floor = cuts.last().map_or(0, |(_, count)| *count);
            if let Some(&(at, count)) = samples
                .iter()
                .filter(|(_, count)| *count > floor && *count < self.total)
                .min_by_key(|(_, count)| count.abs_diff(share))
            {
                cuts.push((at, count));
            }
            share += unit;
        }
        cuts.into_iter().map(|(at, _)| at).collect()
    }

    /// The most matches any part between `cuts` holds.
    fn largest(&self, cuts: &[i64], samples: &[(i64, usize)]) -> usize {
        let mut before = 0;
        let mut largest = 0;
        for cut in cuts {
            let count = samples
                .iter()
                .find(|(secs, _)| secs == cut)
                .map_or(before, |(_, count)| *count);
            largest = largest.max(count.saturating_sub(before));
            before = count;
        }
        largest.max(self.total.saturating_sub(before))
    }

    /// Adjacent samples more than a part ([`Self::unit`]) apart in count,
    /// and more than a second apart in time: where a finer probe can place a
    /// cut.
    fn too_full(&self, samples: &[(i64, usize)]) -> Vec<(i64, i64)> {
        let unit = self.unit();
        samples
            .windows(2)
            .filter(|pair| pair[1].1.saturating_sub(pair[0].1) > unit && pair[1].0 - pair[0].0 > 1)
            .map(|pair| (pair[0].0, pair[1].0))
            .collect()
    }
}

/// `count` dates strictly inside `(low, high)`, evenly apart: where nothing
/// says where the matches are.
fn evenly(low: i64, high: i64, count: usize) -> Vec<i64> {
    let parts = i64::try_from(count).unwrap_or(i64::MAX).saturating_add(1);
    let mut points = (1..parts)
        .map(|at| low + (high - low) * at / parts)
        .filter(|at| *at > low && *at < high)
        .collect::<Vec<_>>();
    points.dedup();
    points
}

/// `count` dates strictly inside `(low, high)`, denser toward both ends:
/// `span / 2^i` from each end, so a range whose matches crowd its newest
/// days (most searches: GitHub grows) or its oldest is still cut where they
/// are.
fn spread(low: i64, high: i64, count: usize) -> Vec<i64> {
    let span = high - low;
    let mut points = Vec::with_capacity(count);
    let mut step = span / 2;
    while points.len() < count && step >= 1 {
        for at in [low + step, high - step] {
            if at > low && at < high && !points.contains(&at) && points.len() < count {
                points.push(at);
            }
        }
        step /= 2;
    }
    points.sort_unstable();
    points
}

pub(super) fn repository_output(
    value: Value,
    query: &GhSearchRepoQuery,
    repositories_empty: bool,
    provider_incomplete: bool,
    (provider_capped, split): (bool, Option<Value>),
) -> ToolData {
    let mut output = ToolData::from(value);
    // The matches past the window are reached by splitting the search: the
    // call rides the first page, where the cap is first stated, as the row's
    // own `next.split` (the only way to the rest, never an optional lead).
    if let Some(split) = split {
        output.data["calls"]["split"] = split;
        if let Some(cap) = output.data["warnings"]
            .as_array_mut()
            .and_then(|warnings| warnings.iter_mut().find(|w| is_cap_warning(w)))
        {
            *cap = Value::String(format!(
                "{} {SPLIT_ROUTE}",
                cap.as_str().unwrap_or_default()
            ));
        }
    }
    // No rows is empty whether or not GitHub finished the search, as
    // ghSearchCode reports it: an incomplete page keeps its retry (the CLI
    // exits 1, nothing printed), and only a complete one is worth broadening.
    if repositories_empty && !provider_capped {
        output.status = Some("empty");
        if !provider_incomplete {
            match broaden_search(query) {
                Some(broader) => {
                    // A lone phrase's first broader search is its words apart.
                    if lone_phrase(query) {
                        octocode_runtime_base::response::result::add_hints(
                            &mut output.data,
                            [PHRASE_WORDS_HINT],
                        );
                    }
                    set_broadened(&mut output.data, &copied_search(query), broader);
                }
                // A lone phrase can lose words; a lone word has nothing to
                // drop, and the empty status is the answer.
                None if lone_phrase(query) => set_no_broader(&mut output.data),
                None => {}
            }
        }
    }
    octocode_runtime_base::response::result::finish_calls(&mut output.data);
    output
}

/// The one keyword of a search, when it holds several words (one exact
/// phrase): the only empty search with nothing to broaden whose next query
/// changes the words.
fn lone_phrase(query: &GhSearchRepoQuery) -> bool {
    matches!(
        super::access::keywords(query).as_slice(),
        [lone] if lone.split_whitespace().nth(1).is_some()
    )
}

/// The repository-search qualifiers a keyword can spell, with the field that
/// carries each: a keyword matches text, so `language:rust` or
/// `stars:>1000` finds nothing the filter would.
const QUALIFIER_FIELDS: &[Qualifier] = &[
    qualifier!(["language", "lang"] => "filters.language"),
    qualifier!(["stars"] => range "filters.stars"),
    qualifier!(["forks"] => range "filters.forks"),
    qualifier!(["size"] => range "filters.sizeKiB"),
    qualifier!(["good-first-issues"] => range "filters.goodFirstIssueCount"),
    qualifier!(["help-wanted-issues"] => range "filters.helpWantedIssueCount"),
    qualifier!(["topic"] => "filters.topics"),
    qualifier!(["license"] => "filters.license"),
    qualifier!(["created"] => "filters.createdAt" ("`{from, to}` date-times")),
    qualifier!(["pushed"] => "filters.pushedAt" ("`{from, to}` date-times")),
    qualifier!(["archived"] => "filters.archive" ("`exclude`, `include` or `only`")),
    qualifier!(["is", "visibility"] => "filters.visibility" ("`public`, `private` or `internal`")),
    qualifier!(["in"] => "matchIn" ("`name`, `description`, `readme` or `topics`")),
    qualifier!(["user", "org"] => "owner"),
];

/// A hint per keyword spelled as a repository-search qualifier that names the
/// field carrying it.
fn qualifier_keyword_hints(keywords: &[&str]) -> Vec<String> {
    crate::qualifier_keywords::hints(keywords, QUALIFIER_FIELDS)
}

/// A keyword spelled as a repository-search qualifier (`language:rust`)
/// matches text, so the search returns repositories that merely mention it,
/// with no signal: the call is refused, naming the field that carries it.
pub(super) fn reject_qualifier_keywords<S: AsRef<str>>(
    keywords: &[S],
) -> Result<(), octocode_github::ProviderError> {
    let keywords: Vec<&str> = keywords.iter().map(AsRef::as_ref).collect();
    let hints = qualifier_keyword_hints(&keywords);
    if hints.is_empty() {
        return Ok(());
    }
    Err(octocode_github::ProviderError::new(
        octocode_github::ProviderErrorKind::Validation,
        hints.join(" "),
    ))
}
