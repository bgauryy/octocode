//! Where a repository page leads: archived rows, the rest of a search past
//! GitHub's 1,000-result window, an empty search's wider ones, a keyword
//! GitHub would misread as its repair.
use super::{FILTERS, GhSearchRepoQuery, access, keywords, query};
use crate::qualifier_keywords::{Qualifier, qualifier, set_to};
use octocode_contract_types::KeptRepositories;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::broaden::{Broaden, broaden};
use octocode_runtime_base::response::pages::counted;
use octocode_runtime_base::response::result::{Continuation, ToolData, query_row, rows_per_call};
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

/// The search `query` with the repositories its `archive` and `fork` leave
/// out included, from its first page; `None` when it leaves none out.
fn include_hidden(query: &GhSearchRepoQuery) -> Option<Value> {
    let archived = access::archive(query) != KeptRepositories::Include;
    let forks = access::fork(query) != KeptRepositories::Include;
    let mut row = copied_search(query);
    for field in [archived.then_some("archive"), forks.then_some("fork")]
        .into_iter()
        .flatten()
    {
        row["filters"][field] = json!("include");
    }
    (archived || forks).then(|| Continuation::related(ToolId::GhSearchRepo, row).build())
}

/// `rows` as their lead lists them, each without its contract defaults.
fn listed(lead: &Value) -> Vec<Value> {
    lead.pointer("/input/queries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// An empty search asked wider: its wire row and how it differs, in words
/// that follow "No match:".
pub(super) struct Wider {
    row: Value,
    pub(super) label: String,
    /// The search it sends GitHub, for its match count.
    pub(super) terms: String,
}

/// The searches that ask an empty `query` wider, the nearest first: archived
/// repositories and forks included where it leaves them out, a phrase's words
/// apart, then each filter and each keyword dropped ([`broaden`]), the last
/// keyword first. A search that keeps neither a keyword nor an owner asks
/// nothing of what was asked (every Rust repository), and one GitHub would be
/// sent in the same words answers nothing new: neither is offered. Nor is one
/// without its `archive` or `fork` filter, whose default leaves repositories
/// out.
pub(super) fn wider_searches(query: &GhSearchRepoQuery) -> Vec<Wider> {
    let asked = copied_search(query);
    let combined =
        keywords::parse(&access::keywords(query)).is_ok_and(|keywords| keywords.combined());
    let mut rows = Vec::new();
    // A listing counts the archived repositories it left out and leads to
    // them itself ([`super::Page::build`]).
    if (matches!(query, GhSearchRepoQuery::Search(_))
        || access::archive(query) == KeptRepositories::Only)
        && let Some(hidden) = include_hidden(query)
    {
        rows.extend(listed(&hidden));
    }
    if let Some(lead) = broaden(
        ToolId::GhSearchRepo,
        &asked,
        &Broaden {
            strip: &[],
            groups: FILTERS,
            split_lone_keyword: false,
            loosen_phrase: !combined,
        },
        rows_per_call(ToolId::GhSearchRepo),
    ) {
        rows.extend(listed(&lead));
    }
    // Both sides of a comparison leave out the contract's defaults.
    let asked = listed(&Continuation::related(ToolId::GhSearchRepo, asked).build());
    let (asked, sent) = (
        asked.first().cloned().unwrap_or_default(),
        query::repositories(query),
    );
    rows.into_iter()
        .filter(|row| row.get("keywords").is_some() || row.get("owner").is_some())
        .filter(|row| {
            ["archive", "fork"].into_iter().all(|field| {
                let kept = kept(row, field);
                kept == self::kept(&asked, field) || kept == Some("include")
            })
        })
        .filter_map(|row| {
            let wider = serde_json::from_value::<GhSearchRepoQuery>(row.clone()).ok()?;
            keywords::parse(&access::keywords(&wider)).ok()?;
            let terms = query::repositories(&wider);
            (terms != sent).then(|| Wider {
                label: difference(&asked, &row),
                row,
                terms,
            })
        })
        .take(rows_per_call(ToolId::GhSearchRepo))
        .collect()
}

/// What the `archive` or `fork` filter `row` sets keeps.
fn kept<'row>(row: &'row Value, field: &str) -> Option<&'row str> {
    row["filters"][field].as_str()
}

/// How `wider` differs from `asked`: the narrowing it lifts.
fn difference(asked: &Value, wider: &Value) -> String {
    let words = |row: &Value| -> Vec<String> {
        row["keywords"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|word| word.as_str().map(str::to_owned))
            .collect()
    };
    let (held, kept) = (words(asked), words(wider));
    if kept.len() > held.len() {
        return format!("`{}` as separate words", held.join(" "));
    }
    if let Some(dropped) = held.iter().find(|word| !kept.contains(word)) {
        return format!("without `{dropped}`");
    }
    let shown = [
        ("archive", "archived repositories", "active repositories"),
        ("fork", "forks", "repositories that are no fork"),
    ]
    .into_iter()
    .filter_map(|(field, marked, others)| {
        match (self::kept(asked, field), self::kept(wider, field)) {
            (Some("include"), _) | (_, None | Some("exclude" | "only")) => None,
            (Some("only"), _) => Some(others),
            _ => Some(marked),
        }
    })
    .collect::<Vec<_>>();
    if !shown.is_empty() {
        return format!("with {}", shown.join(" and "));
    }
    let filters = |row: &Value| row["filters"].as_object().cloned().unwrap_or_default();
    let kept = filters(wider);
    filters(asked)
        .keys()
        .find(|filter| !kept.contains_key(*filter))
        .map_or_else(
            || "without matchIn".to_owned(),
            |filter| format!("without filters.{filter}"),
        )
}

/// What an empty search leads to: the wider searches that match something,
/// each by its match count where GitHub stated one, or the fact that none
/// does, which ends that route without a call.
pub(super) struct Widening {
    pub(super) hint: String,
    lead: Option<Value>,
}

/// `searches` with their match `counts`, as the row's one lead and hint.
pub(super) fn widening(searches: Vec<Wider>, counts: &[Option<usize>]) -> Option<Widening> {
    if searches.is_empty() {
        return None;
    }
    let count = |at: usize| counts.get(at).copied().flatten();
    let labels = |searches: &[(usize, Wider)]| {
        searches
            .iter()
            .map(|(at, search)| match count(*at) {
                Some(found @ 1..) => format!(
                    "{} ({})",
                    search.label,
                    counted(
                        octocode_engine::num::saturating_u64(found),
                        "match",
                        "matches"
                    )
                ),
                _ => search.label.clone(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (none, some): (Vec<_>, Vec<_>) = searches
        .into_iter()
        .enumerate()
        .partition(|(at, _)| count(*at) == Some(0));
    if some.is_empty() {
        return Some(Widening {
            hint: format!("No match, nor {}: try other words.", labels(&none)),
            lead: None,
        });
    }
    let hint = format!(
        "No match. related[] runs {} for this query — {}.",
        counted(some.len(), "search", "searches"),
        labels(&some)
    );
    let rows = some
        .into_iter()
        .map(|(_, search)| search.row)
        .collect::<Vec<_>>();
    let lead = Continuation::related_input(ToolId::GhSearchRepo, json!({ "queries": rows }));
    Some(Widening {
        hint,
        lead: Some(lead.build()),
    })
}

/// The searches that ask what keywords GitHub cannot combine ask
/// ([`keywords::Refusal`]), one batch call.
pub(super) fn one_search_per_combination(
    query: &GhSearchRepoQuery,
    searches: Vec<Vec<String>>,
) -> Option<Value> {
    let rows = searches
        .into_iter()
        .map(|keywords| {
            let mut row = copied_search(query);
            row["keywords"] = json!(keywords);
            row
        })
        .collect::<Vec<_>>();
    (!rows.is_empty()).then(|| {
        Continuation::related_input(ToolId::GhSearchRepo, json!({ "queries": rows })).build()
    })
}

/// When GitHub's first repositories were created (October 2007): no
/// repository is older, so a creation-date split weighs its lower half from
/// here (that half itself stays open below).
const FIRST_REPOSITORY_SECS: i64 = 1_191_196_800;

/// How long GitHub's public repositories take to double: 21% of those of
/// 2026-12-12 were created by 2021, 75% by 2026 (live counts).
const DOUBLING_SECS: f64 = 2.74 * 365.25 * 86_400.0;

/// The route [`split_by_creation`] adds to the provider-cap warning.
const SPLIT_ROUTE: &str = "next.split reaches the rest.";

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
    let created = access::filters(query).and_then(|filters| filters.created_at.as_ref());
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

/// The newest creation moment a split weighs, for a call at `now_secs`:
/// `now_secs` rounded up to the next whole search window
/// ([`octocode_github::SEARCH_REUSE_WINDOW`]), so a repeat inside it, which
/// reuses the page, states the same parts. Nothing is created after now, and
/// the last part has no upper bound.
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

/// The seconds inside `low..high` that cut it into `parts` of about as many
/// repositories each, were they created as GitHub's are: doubling every
/// [`DOUBLING_SECS`], so evenly in a range far shorter than that.
fn growth_cuts(low: i64, high: i64, parts: usize) -> Vec<i64> {
    let span = (high - low) as f64;
    let grown = (span / DOUBLING_SECS).exp2() - 1.0;
    let mut cuts = (1..parts)
        .map(|part| part as f64 / parts as f64)
        .filter_map(|share| {
            let into = DOUBLING_SECS * (1.0 + share * grown).log2();
            let into = std::time::Duration::try_from_secs_f64(into).ok()?;
            Some(low + i64::try_from(into.as_secs()).ok()?)
        })
        .filter(|cut| (low..high).contains(cut))
        .collect::<Vec<_>>();
    cuts.dedup();
    cuts
}

/// A search past GitHub's 1,000-result window, split by creation date into
/// one call's searches: disjoint at whole seconds inside the search's own
/// creation range and together every match. Nothing is asked for it: the
/// parts follow GitHub's growth ([`growth_cuts`]), and a part that itself
/// runs past the window states its own split, so each match is reached
/// however unevenly they were created. `None` for a listing, or a range of
/// one second.
pub(super) fn split_by_creation(query: &GhSearchRepoQuery, now_secs: i64) -> Option<Value> {
    let GhSearchRepoQuery::Search(_) = query else {
        return None;
    };
    let (low, high) = created_bounds(query, now_secs);
    let cuts = growth_cuts(low, high, rows_per_call(ToolId::GhSearchRepo).max(2));
    if cuts.is_empty() {
        return None;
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
    Some(Continuation::continued_input(ToolId::GhSearchRepo, json!({ "queries": rows })).build())
}

pub(super) fn repository_output(
    value: Value,
    widened: Option<&Widening>,
    repositories_empty: bool,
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
    // exits 1, nothing printed), and only a complete one is worth widening.
    if repositories_empty && !provider_capped {
        output.status = Some("empty");
        if let Some(widened) = widened {
            octocode_runtime_base::response::result::add_hints(
                &mut output.data,
                [widened.hint.as_str()],
            );
            if let Some(lead) = &widened.lead {
                octocode_runtime_base::response::result::attach_related(
                    &mut output.data,
                    lead.clone(),
                );
            }
        }
    }
    octocode_runtime_base::response::result::finish_calls(&mut output.data);
    output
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
    Qualifier {
        names: &["topic"],
        field: |value| set_to("filters.topics", &serde_json::json!([value]).to_string()),
    },
    qualifier!(["license"] => "filters.license"),
    qualifier!(["created"] => "filters.createdAt" ("`{from, to}` date-times")),
    qualifier!(["pushed"] => "filters.pushedAt" ("`{from, to}` date-times")),
    qualifier!(["archived"] => "filters.archive" ("`exclude`, `include` or `only`")),
    Qualifier {
        names: &["is", "visibility"],
        field: |value| {
            if value.eq_ignore_ascii_case("sponsorable") {
                return "set `filters.isSponsorable` to `true`".to_owned();
            }
            format!(
                "set `filters.visibility` (`public`, `private` or `internal`; the qualifier's value is `{value}`)"
            )
        },
    },
    qualifier!(["in"] => "matchIn" ("a list of `name`, `description`, `readme` or `topics`")),
    qualifier!(["user", "org"] => "owner"),
    Qualifier {
        names: &["repo"],
        field: |value| match value.split_once('/') {
            Some((owner, repo)) => format!("set `owner` to `{owner}` and `repo` to `{repo}`"),
            None => format!("set `repo` to `{value}` beside its `owner`"),
        },
    },
    Qualifier {
        names: &["fork"],
        // GitHub's `fork:true` adds forks; `fork:only` keeps nothing else.
        field: |value| match value.to_ascii_lowercase().as_str() {
            "true" => set_to("filters.fork", "include"),
            "false" => set_to("filters.fork", "exclude"),
            _ => set_to("filters.fork", "only"),
        },
    },
];

/// A hint per word of `keywords` spelled as a repository-search qualifier,
/// alone or inside a longer keyword, that names the field carrying it; for
/// one it would exclude, that no field does.
fn qualifier_keyword_hints(keywords: &[&str]) -> Vec<String> {
    let mut hints = Vec::new();
    for keyword in keywords {
        let words = keywords::words(keyword);
        let held = hints.len();
        for (at, word) in words.iter().enumerate() {
            let plain = word.replace('"', "");
            let negated = plain.strip_prefix('-');
            let hint =
                crate::qualifier_keywords::hints(&[negated.unwrap_or(&plain)], QUALIFIER_FIELDS);
            let excludes =
                negated.is_some() || at.checked_sub(1).is_some_and(|at| words[at] == "NOT");
            if excludes && !hint.is_empty() {
                hints.push(format!(
                    "Keyword `{word}` matches text, and no filter leaves a value out: drop it and judge each row by its `fields`."
                ));
            } else if !word.starts_with('"') {
                hints.extend(hint);
            }
        }
        // `language: rust`: a name apart from its value.
        if hints.len() == held {
            hints.extend(crate::qualifier_keywords::hints(
                &[keyword],
                QUALIFIER_FIELDS,
            ));
        }
    }
    hints
}

/// A keyword holding a repository-search qualifier (`language:rust`)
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

#[test]
fn qualifier_repairs_name_public_fields() {
    crate::qualifier_keywords::assert_declared("ghSearchRepo", QUALIFIER_FIELDS);
}
