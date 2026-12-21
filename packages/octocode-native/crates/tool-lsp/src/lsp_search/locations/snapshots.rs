//! Semantic snapshots that pin pages, and the item and document-symbol
//! payloads they cover.
use super::super::render::{NextPage, OUTLINE_DEPTH};
use super::*;

pub(in super::super) fn semantic_snapshot(
    query: &LspSearchQuery,
    kind: &str,
    items: &[Value],
) -> String {
    salted_snapshot(query, kind, items, None)
}

/// [`semantic_snapshot`] that also digests `salt` when there is one.
pub(super) fn salted_snapshot(
    query: &LspSearchQuery,
    kind: &str,
    items: &[Value],
    salt: Option<&str>,
) -> String {
    let mut scope = lsp_search_query::to_row(query);
    if let Some(object) = scope.as_object_mut() {
        for field in ["page", "snapshot"] {
            object.remove(field);
        }
    }
    // Canonical form: a continuation lists the query's fields in a
    // different order than the caller did, and the digest must not care.
    let mut identity = json!({
        "query": scope,
        "operation": kind,
        "items": items,
    });
    if let Some(salt) = salt {
        identity["salt"] = json!(salt);
    }
    let canonical =
        octocode_engine::digest::canonical_json(identity, octocode_engine::digest::Nulls::Drop);
    // v3: object rows, 1-based columns, matchCount totals, pageSize on
    // every page.
    format!(
        "lsp-v3:{}",
        octocode_runtime_base::digest::json_sha256(&canonical)
    )
}

/// The prefix of a location walk's snapshot: the rows its later page has
/// left to serve, before their digest (`rest-<count>:<digest>`).
const REST: &str = "rest-";

/// The snapshot a location walk's next page pins: the rows not yet served
/// (`rest`, the answer's tail), counted and digested. An edit that changes
/// only rows already served leaves the tail, and so the walk, as it was.
fn rest_snapshot(query: &LspSearchQuery, kind: &str, rest: &[Value], salt: Option<&str>) -> String {
    format!(
        "{REST}{}:{}",
        rest.len(),
        salted_snapshot(query, kind, rest, salt)
    )
}

/// Where the rows a later page's snapshot (`pinned`) left start in an
/// answer of `len` rows; `None` for a snapshot that pins no rest.
pub(super) fn pinned_start(pinned: &str, len: usize) -> Option<usize> {
    let (count, _) = pinned.strip_prefix(REST)?.split_once(':')?;
    len.checked_sub(count.parse::<usize>().ok()?)
}

/// Where a location page starts in `entries` (the whole sorted answer,
/// priced `sizes`): page 1 at the first row; a later page where the tail
/// its snapshot pinned starts, when that tail is unchanged (`None` when it
/// changed: a stale walk). A later page without a snapshot pages the
/// current answer by number.
pub(super) fn rest_start(
    query: &LspSearchQuery,
    kind: &str,
    entries: &[Value],
    salt: Option<&str>,
    budget: usize,
    sizes: &[usize],
) -> Option<usize> {
    let page = lsp_search_query::page(query).unwrap_or(1);
    if page <= 1 {
        return Some(0);
    }
    let Some(pinned) = lsp_search_query::snapshot(query) else {
        let (range, _, _) = page_window(page, &Pages::of(query, budget, sizes, ""));
        return Some(range.start);
    };
    let (_, digest) = pinned.strip_prefix(REST)?.split_once(':')?;
    let start = pinned_start(pinned, entries.len())?;
    (salted_snapshot(query, kind, &entries[start..], salt) == digest).then_some(start)
}

/// The page of `entries` from `start`: as many rows as its budget holds,
/// its pagination over the whole answer, and the next page pinned to the
/// rows it leaves ([`rest_snapshot`]). With `matches`, the pagination
/// counts the hits each row holds (its `sites`, a file summary's
/// `matchCount`), as the answer's `matchCount` does.
pub(super) fn rest_window(
    query: &LspSearchQuery,
    (kind, salt): (&str, Option<&str>),
    entries: &[Value],
    (budget, matches): (usize, bool),
    sizes: &[usize],
    start: usize,
) -> (std::ops::Range<usize>, Value, Option<NextPage>) {
    let page = lsp_search_query::page(query).unwrap_or(1).max(1);
    let total = entries.len();
    let start = start.min(total);
    let cut = octocode_runtime_base::response::page_windows::select(
        octocode_runtime_base::response::page_windows::Paging::of(
            lsp_search_query::limit(query),
            budget,
        ),
        &sizes[start..],
        1,
    );
    let range = start + cut.range.start..start + cut.range.end;
    let facts = if matches {
        let hits = |rows: &[Value]| rows.iter().map(hits_of).sum::<usize>();
        octocode_runtime_base::response::pages::PageFacts::counted(
            hits(&entries[..range.start]),
            hits(&entries[range.clone()]),
            hits(entries),
        )
        .with_unit("matches")
    } else {
        octocode_runtime_base::response::pages::PageFacts::counted(range.start, range.len(), total)
    };
    let next = (range.end < total).then(|| NextPage {
        page: usize::try_from(page)
            .unwrap_or(usize::MAX)
            .saturating_add(1),
        snapshot: rest_snapshot(query, kind, &entries[range.end..], salt),
    });
    (range, facts.to_value(), next)
}

/// The hits a row holds: its `sites`, a file summary's `matchCount`, else one.
fn hits_of(row: &Value) -> usize {
    row.get("sites")
        .and_then(Value::as_array)
        .map(Vec::len)
        .or_else(|| {
            row.get("matchCount")
                .and_then(Value::as_u64)
                .map(octocode_engine::num::saturating_usize)
        })
        .unwrap_or(1)
        .max(1)
}

/// A later page whose `snapshot` no longer matches the current answer; a
/// page without one pins nothing and pages the current answer.
pub(in super::super) fn snapshot_mismatch(query: &LspSearchQuery, actual: &str) -> bool {
    lsp_search_query::page(query).unwrap_or(1) > 1
        && lsp_search_query::snapshot(query).is_some_and(|pinned| pinned != actual)
}

/// The stale-snapshot row; its restart walks from the first location page
/// of the first importer window.
pub(in super::super) fn snapshot_changed(query: &LspSearchQuery) -> Value {
    octocode_runtime_base::response::result::stale_snapshot(
        octocode_runtime_base::response::result::restart_query(
            ToolId::LspSearch,
            &lsp_search_query::to_row(query),
        ),
    )
}

pub(in super::super) fn items_payload(
    query: &LspSearchQuery,
    kind: &str,
    value: Value,
    budget: usize,
) -> Value {
    salted_items_payload(query, kind, value, None, budget, plain_sizes)
}

/// [`items_payload`] whose snapshot also covers `salt` (see
/// [`salted_locations`]) and whose rows cost a page what `sizes` says they
/// print as.
pub(in super::super) fn salted_items_payload(
    query: &LspSearchQuery,
    kind: &str,
    value: Value,
    salt: Option<&str>,
    budget: usize,
    sizes: impl FnOnce(&[Value]) -> Vec<usize>,
) -> Value {
    let raw_items = into_items(value);
    if kind == "documentSymbols" {
        return document_symbols_payload(query, &raw_items, budget);
    }
    let sizes = sizes(&raw_items);
    // A later page continues from the rows it has not yet served, when
    // they are unchanged ([`rest_start`]): an answer now empty is stale.
    let Some(start) = rest_start(query, kind, &raw_items, salt, budget, &sizes) else {
        return snapshot_changed(query);
    };
    if raw_items.is_empty() {
        if kind == "diagnostics" {
            return empty(query, "noDiagnostics", None, true);
        }
        return no_answer(
            query,
            "noLocations",
            &format!("{} returned no results", lsp_search_query::operation(query)),
        );
    }
    let (range, pagination, next_page) = rest_window(
        query,
        (kind, salt),
        &raw_items,
        (budget, false),
        &sizes,
        start,
    );
    let page = raw_items[range].to_vec();
    let mut row = json!({
        "operation": lsp_search_query::operation(query),
        "matches": page,
        "lsp": { "serverAvailable": true },
        "pagination": pagination
    });
    offer_next_page(query, &mut row, next_page);
    row
}

/// The `documentSymbols` page of `raw_items`. With `maxDepth`, the walk
/// serves the declarations at most that deep first (each holding its
/// members down to the bound), then the members below it, each listed once
/// with its `parent`; a page never mixes the two, and each declaration at
/// the bound counts the members it leaves for those pages in a warning.
pub(super) fn document_symbols_payload(
    query: &LspSearchQuery,
    raw_items: &[Value],
    budget: usize,
) -> Value {
    // An outline is declarations and their members; a callable's children
    // are its body's own symbols, listed only with `locals` and counted.
    let mut left_out = 0;
    let outline = if lsp_search_query::locals(query) {
        raw_items.to_vec()
    } else {
        raw_items
            .iter()
            .map(|item| without_body_symbols(item, &mut left_out))
            .collect()
    };
    let mut symbols = Vec::new();
    for item in &outline {
        flatten_document_symbol(item, &mut symbols, None);
    }
    // The outline's kinds as the document's language names them, and each
    // name beside its kind without the kind word a server label leads with
    // (`impl Greeter`, kind `impl`, is named `Greeter`), in the rows and in
    // the `parent` their members name.
    let path = lsp_search_query::path(query).unwrap_or_default();
    let mut renamed =
        std::collections::HashMap::<(String, u64), String, foldhash::fast::FixedState>::default();
    for symbol in &mut symbols {
        let Some(kind) = symbol.get("kind").and_then(Value::as_str) else {
            continue;
        };
        let kind = crate::lsp_search::render::kind_in(kind.to_owned(), path);
        if let Some(name) = symbol.get("name").and_then(Value::as_str) {
            let named = crate::lsp_search::render::outline_name(name, &kind);
            if named != name {
                let line = symbol.get("line").and_then(Value::as_u64).unwrap_or(0);
                renamed.insert((name.to_owned(), line), named.to_owned());
                symbol["name"] = json!(named);
            }
        }
        symbol["kind"] = json!(kind);
    }
    for symbol in &mut symbols {
        let parent = symbol.get("parent").and_then(Value::as_str);
        let line = symbol.get("parentLine").and_then(Value::as_u64);
        if let (Some(parent), Some(line)) = (parent, line)
            && let Some(named) = renamed.get(&(parent.to_owned(), line))
        {
            symbol["parent"] = json!(named);
        }
    }
    let bound = lsp_search_query::max_depth(query);
    if let Some(bound) = bound {
        count_members_below(&mut symbols, bound);
    }
    symbols.sort_by_key(|symbol| {
        (
            symbol.get("line").and_then(Value::as_u64).unwrap_or(0),
            symbol.get("character").and_then(Value::as_u64).unwrap_or(0),
        )
    });
    let snapshot = semantic_snapshot(query, "documentSymbols", &symbols);
    if snapshot_mismatch(query, &snapshot) {
        return snapshot_changed(query);
    }
    let (within, below): (Vec<Value>, Vec<Value>) = symbols.iter().cloned().partition(|symbol| {
        bound.is_none_or(|bound| {
            symbol
                .get(OUTLINE_DEPTH)
                .and_then(Value::as_u64)
                .unwrap_or(1)
                <= bound
        })
    });
    let (within, below) = (Segment::of(within), Segment::of(below));
    let within_pages = Pages::of(query, budget, &within.sizes, &snapshot);
    // The pages the declarations within the bound take; the members below
    // it start on the page after the last of them.
    let shallow = (!below.rows.is_empty()).then(|| page_count(&within_pages));
    let page = lsp_search_query::page(query).unwrap_or(1);
    let below_pages = Pages::of(query, budget, &below.sizes, &snapshot);
    let (segment, pages, local, before) = match shallow {
        Some(shallow) if page > shallow => {
            (&below, &below_pages, page - shallow, within.rows.len())
        }
        _ => (&within, &within_pages, page, 0),
    };
    let (window, mut pagination, mut next_page) = page_window(local, pages);
    let members_follow = shallow.is_some_and(|shallow| page == shallow);
    if members_follow {
        next_page = Some(NextPage {
            page: 0,
            snapshot: snapshot.clone(),
        });
    }
    // The walk's page numbers run on across both parts.
    if let Some(next) = &mut next_page {
        next.page = usize::try_from(page)
            .unwrap_or(usize::MAX)
            .saturating_add(1);
    }
    let page_rows = if window.is_empty() {
        Vec::new()
    } else {
        segment.rows[segment.spans[window.start].start..segment.spans[window.end - 1].end].to_vec()
    };
    // A page is cut at top-level rows, but the outline serves each with its
    // members: the block counts the rows served, members included (as an
    // structureSearch outline does), so a stated total is what the walk delivers.
    if let Some(block) = pagination.as_object_mut() {
        let at = segment
            .spans
            .get(window.start)
            .map_or(segment.rows.len(), |span| span.start);
        for (key, rows) in [
            ("offset", before + at),
            ("length", page_rows.len()),
            ("total", symbols.len()),
        ] {
            if let Some(stated) = block.get_mut(key) {
                *stated = json!(rows);
            }
        }
        if members_follow {
            block.insert("hasMore".into(), json!(true));
        }
    }
    let mut row = json!({
        "operation": lsp_search_query::operation(query),
        "symbols": document_symbol_rows(&page_rows, &symbols),
        "lsp": {
            "serverAvailable": true,
            "provider": "documentSymbolProvider"
        },
        "pagination": pagination
    });
    if let Some(bound) = bound {
        octocode_runtime_base::response::paging::push_warnings(
            &mut row,
            members_below_warning(bound, &page_rows),
        );
    }
    // What the outline left out is coverage: evidence rows keep warnings.
    if left_out > 0 {
        octocode_runtime_base::response::paging::push_warnings(
            &mut row,
            [format!(
                "{} inside function and method bodies left out: locals: true lists {}.",
                octocode_engine::text::counted(
                    u64::try_from(left_out).unwrap_or(u64::MAX),
                    "symbol",
                    "symbols"
                ),
                if left_out == 1 { "it" } else { "them" }
            )],
        );
    }
    offer_next_page(query, &mut row, next_page);
    row
}

/// Internal to a flattened symbol at an outline's `maxDepth`: how many
/// members below the bound it holds.
const MEMBERS_BELOW: &str = "_membersBelow";

/// Count on each symbol at depth `bound` the symbols below it: in preorder
/// (as [`flatten_document_symbol`] lists them), every deeper symbol after
/// one at the bound, until the next symbol at most that deep, is its member.
fn count_members_below(symbols: &mut [Value], bound: u64) {
    let mut holder = None;
    for index in 0..symbols.len() {
        let depth = symbols[index]
            .get(OUTLINE_DEPTH)
            .and_then(Value::as_u64)
            .unwrap_or(1);
        if depth <= bound {
            holder = (depth == bound).then_some(index);
            continue;
        }
        if let Some(holder) = holder {
            let count = symbols[holder]
                .get(MEMBERS_BELOW)
                .and_then(Value::as_u64)
                .unwrap_or(0);
            symbols[holder][MEMBERS_BELOW] = json!(count + 1);
        }
    }
}

/// The warning of an outline page whose declarations at `bound` hold
/// members below it: each by name and line, with how many, listed on the
/// pages after the outline.
fn members_below_warning(bound: u64, page: &[Value]) -> Option<String> {
    let counted = page
        .iter()
        .filter_map(|symbol| {
            let count = symbol.get(MEMBERS_BELOW).and_then(Value::as_u64)?;
            Some(format!(
                "{} (line {}): {count}",
                symbol["name"].as_str().unwrap_or_default(),
                symbol["line"].as_u64().unwrap_or(0)
            ))
        })
        .collect::<Vec<_>>();
    (!counted.is_empty()).then(|| {
        format!(
            "Members below maxDepth {bound} are listed on the pages after the outline (next), each naming its parent: {}.",
            counted.join(", ")
        )
    })
}

/// One part of a bounded outline: its rows in source order, one span per
/// top-level row (a member whose holder is in another part is one), and
/// what each span prints as.
struct Segment {
    rows: Vec<Value>,
    spans: Vec<std::ops::Range<usize>>,
    sizes: Vec<usize>,
}

impl Segment {
    fn of(rows: Vec<Value>) -> Self {
        // Pages count top-level rows, each with its members; a row costs
        // what it prints as, not its raw provider objects.
        let spans = octocode_runtime_base::response::symbol_outline::top_level_spans(&rows);
        let sizes = spans
            .iter()
            .map(|span| {
                octocode_engine::json_size::utf16_units(&document_symbol_rows(
                    &rows[span.clone()],
                    &[],
                ))
                .unwrap_or(0)
                    + 1
            })
            .collect();
        Self { rows, spans, sizes }
    }
}

/// How many pages `pages` cut: the first page that offers no next one.
fn page_count(pages: &Pages<'_>) -> u32 {
    let mut page = 1;
    while page_window(page, pages).2.is_some() {
        page += 1;
    }
    page
}

/// The kinds whose children are a body's own symbols (its locals, the keys of
/// an object it builds), not the file's outline.
const CALLABLE_KINDS: [&str; 3] = ["function", "method", "constructor"];

/// `symbol` with every callable's children dropped, counted in `left_out`.
fn without_body_symbols(symbol: &Value, left_out: &mut usize) -> Value {
    let mut symbol = symbol.clone();
    let callable = CALLABLE_KINDS
        .contains(&crate::lsp_search::render::symbol_kind_name(symbol.get("kind")).as_str());
    if let Some(children) = symbol.get_mut("children").and_then(Value::as_array_mut) {
        if callable {
            *left_out += children.iter().map(with_descendants).sum::<usize>();
            children.clear();
        } else {
            for child in children.iter_mut() {
                *child = without_body_symbols(child, left_out);
            }
        }
    }
    symbol
}

/// A symbol and every symbol nested in it.
fn with_descendants(symbol: &Value) -> usize {
    1 + symbol["children"]
        .as_array()
        .map_or(0, |children| children.iter().map(with_descendants).sum())
}
