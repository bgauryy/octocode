//! Public result shaping for `lspSearch`: locations, symbol lists, and item
//! pages, with content-addressed snapshots and pagination.
//!
//! Coordinate convention (one choke point, every emitted coordinate): lines
//! are **one-based** and characters are **one-based UTF-16 code-unit
//! columns** (LSP `character + 1`). A row states where it sits as `line`,
//! `column` and `endLine` (absent on a one-line range), starting at the
//! symbol itself; an emitted `line` feeds back unchanged as the one-based
//! `line` input.

use super::failure::{empty, no_answer, offer_next_page};
use super::render::{
    Pages, document_symbol_rows, flatten_document_symbol, into_items, page_window, plain_sizes,
    symbol_kind_name, uri_to_path,
};
use super::source::SourceCache;
use crate::lsp_search::lsp_search_query;
use octocode_contract_types::LspSearchQuery;
use octocode_runtime_base::id::ToolId;
use serde_json::{Value, json};

pub mod byte_window;
mod enclosing;
mod kept;
pub(super) use enclosing::state_end_lines;
pub(super) use kept::{later_page, settle_walk};
mod rows;
mod shaping;
mod snapshots;
pub(super) use rows::group_by_file;
use rows::location_sort_key;
use shaping::{DECLARATION_CLIPPED, location_payload};
pub(super) use shaping::{
    RECOVERED_ALIAS, apply_context_lines, cap_declaration_content, compact_location, judge_content,
    public_location,
};
#[cfg(test)]
pub(super) use snapshots::semantic_snapshot;
#[cfg(test)]
pub(super) use snapshots::snapshot_mismatch;
#[cfg(test)]
mod outline_tests;
pub(super) use snapshots::{items_payload, salted_items_payload, snapshot_changed};

/// The one-based place (`line`, `column`, `endLine`) of a zero-based LSP
/// range: where every public row sits.
pub(super) fn public_range(range: &Value) -> Option<Value> {
    let line = range.pointer("/start/line")?.as_u64()?;
    let character = range.pointer("/start/character")?.as_u64()?;
    let mut place = json!({ "line": line + 1, "column": character + 1 });
    place_end(&mut place, last_line(range).unwrap_or(line + 1));
    Some(place)
}

/// The one-based last line of an LSP range. Its end is exclusive: an end at
/// character 0 of a later line ends the range on the line before it.
pub(super) fn last_line(range: &Value) -> Option<u64> {
    let end = range.pointer("/end/line")?.as_u64()?;
    let starts_later_line = range
        .pointer("/start/line")
        .and_then(Value::as_u64)
        .is_some_and(|start| end > start);
    let at_line_start = range.pointer("/end/character").and_then(Value::as_u64) == Some(0);
    Some(if starts_later_line && at_line_start {
        end
    } else {
        end + 1
    })
}

/// Set `place`'s `endLine`, absent when it is the place's `line`.
pub(super) fn place_end(place: &mut Value, end: u64) {
    if place.get("line").and_then(Value::as_u64) != Some(end) {
        place["endLine"] = json!(end);
    }
}

/// The last line a place states: its `endLine`, else its `line`.
pub(super) fn place_last_line(place: &Value) -> Option<u64> {
    place
        .get("endLine")
        .or_else(|| place.get("line"))
        .and_then(Value::as_u64)
}

/// Put `place`'s `line`, `column` and `endLine` on `row`.
pub(super) fn insert_place(row: &mut serde_json::Map<String, Value>, place: Value) {
    if let Value::Object(place) = place {
        row.extend(place);
    }
}

/// Public hover: the server's zero-based `range` becomes the one-based
/// place every other row states.
pub(super) fn public_hover(mut hover: Value) -> Value {
    if let Some(object) = hover.as_object_mut()
        && let Some(range) = object.remove("range")
        && let Some(place) = public_range(&range)
    {
        insert_place(object, place);
    }
    hover
}

/// Public workspace symbol (`SymbolInformation`/`WorkspaceSymbol`): named
/// kind, flattened `uri`, and the one-based place locations state.
pub(super) fn public_workspace_symbol(symbol: &Value) -> Value {
    let mut public = serde_json::Map::new();
    if let Some(name) = symbol.get("name") {
        public.insert("symbolName".into(), name.clone());
    }
    let kind = symbol_kind_name(symbol.get("kind"));
    let kind = match symbol.pointer("/location/uri").and_then(Value::as_str) {
        Some(uri) => super::render::kind_in(kind, uri),
        None => kind,
    };
    public.insert("kind".into(), json!(kind));
    if let Some(container) = symbol
        .get("containerName")
        .and_then(Value::as_str)
        .filter(|container| !container.is_empty())
    {
        public.insert("containerName".into(), json!(container));
    }
    if let Some(uri) = symbol.pointer("/location/uri").and_then(Value::as_str) {
        public.insert("path".into(), json!(uri_to_path(uri)));
    }
    if let Some(mut place) = symbol.pointer("/location/range").and_then(public_range) {
        // A `SymbolInformation` range starts at the declaration (`export`),
        // not at the name: no column, which would mislocate the symbol.
        if let Some(place) = place.as_object_mut() {
            place.remove("column");
        }
        insert_place(&mut public, place);
    }
    Value::Object(public)
}

pub async fn locations(
    query: &LspSearchQuery,
    sources: &mut SourceCache<'_>,
    kind: &str,
    provider: &str,
    snippets: Vec<impl serde::Serialize>,
    budget: usize,
    security: &octocode_runtime_base::security::ContentSecurity,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> Value {
    salted_locations(
        query, sources, kind, provider, snippets, None, budget, security, None, cancel,
    )
    .await
}

/// [`locations`] whose snapshot also covers `salt` (the importer candidate
/// digest), so a later page goes stale when the salt changes.
///
/// With `dispatch`, each call or reference row of the page states the
/// interface or abstract method it reaches the anchor through
/// ([`super::through`]), resolved once the page is cut.
pub(super) async fn salted_locations(
    query: &LspSearchQuery,
    sources: &mut SourceCache<'_>,
    kind: &str,
    provider: &str,
    snippets: Vec<impl serde::Serialize>,
    salt: Option<&str>,
    budget: usize,
    security: &octocode_runtime_base::security::ContentSecurity,
    dispatch: Option<&super::through::Dispatch<'_>>,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> Value {
    // Defense in depth: the engine already refused unauthorized snippet
    // reads; any location still naming an unauthorized path is dropped.
    let mut out_of_policy = Vec::new();
    let mut locations = snippets
        .into_iter()
        .map(|snippet| serde_json::to_value(snippet).unwrap_or(Value::Null))
        .filter(|location| {
            let uri = location.get("uri").and_then(Value::as_str);
            let authorized = uri.is_some_and(|uri| sources.uri_authorized(uri));
            if !authorized {
                out_of_policy.push(uri.unwrap_or_default().to_owned());
            }
            authorized
        })
        .collect::<Vec<_>>();
    let excluded = super::test_scope::retain_locations(query, sources.policy(), &mut locations);
    // Internal shape (exact provider ranges, without engine-only fields) drives
    // ordering, snapshots and grouping; `public_location` shapes emitted rows.
    locations = locations.into_iter().map(compact_location).collect();
    locations.sort_by_key(location_sort_key);
    locations.dedup_by(|a, b| location_sort_key(a) == location_sort_key(b));
    let mut row = if locations.is_empty() {
        // Locations exist but policy withheld them: not an absence.
        if !out_of_policy.is_empty() {
            withheld(
                query,
                &super::recovery::Withheld::of(out_of_policy),
                sources.policy(),
            )
        } else {
            no_answer(
                query,
                "noLocations",
                &format!("{provider} returned no locations"),
            )
        }
    } else {
        let shape = LocationShape {
            kind,
            provider,
            salt,
            budget,
            security,
            dispatch,
            cancel,
        };
        location_page(query, sources, &locations, shape).await
    };
    super::test_scope::disclose(&mut row, excluded);
    row
}

/// What a location page is named and may spend.
struct LocationShape<'a> {
    kind: &'a str,
    provider: &'a str,
    salt: Option<&'a str>,
    budget: usize,
    /// The scanner that redacts the source a byte window is cut from.
    security: &'a octocode_runtime_base::security::ContentSecurity,
    /// Resolves what each call or reference of the page targets.
    dispatch: Option<&'a super::through::Dispatch<'a>>,
    /// The call's cancellation, which the outline parses stop with.
    cancel: &'a dyn octocode_runtime_base::execution::cancel::CancellationCheck,
}

/// The page row of the kept, ordered `locations`: the answer computed once
/// ([`kept::Walked`]), its page cut, and the answer kept for the next page.
async fn location_page(
    query: &LspSearchQuery,
    sources: &mut SourceCache<'_>,
    locations: &[Value],
    shape: LocationShape<'_>,
) -> Value {
    let walked = std::sync::Arc::new(walked(query, sources, locations, &shape).await);
    let Some(start) = snapshots::rest_start(
        query,
        shape.kind,
        &walked.entries,
        shape.salt,
        shape.budget,
        &walked.sizes,
    ) else {
        return snapshot_changed(query);
    };
    let row = page_of(query, sources, shape.security, &walked, start).await;
    kept::keep(&row, &walked, &sources.policy().identity());
    row
}

/// The whole location answer, each row shown as its page serves it.
async fn walked(
    query: &LspSearchQuery,
    sources: &mut SourceCache<'_>,
    locations: &[Value],
    &LocationShape {
        kind,
        provider,
        salt,
        budget,
        security,
        dispatch,
        cancel,
    }: &LocationShape<'_>,
) -> kept::Walked {
    // The files view summarizes per file, so
    // the page unit becomes a file summary.
    let grouped = lsp_search_query::view(query) == "files";
    let mut entries = if grouped {
        group_by_file(locations)
    } else {
        enclosing::annotate(locations.to_vec(), sources, cancel).await
    };
    // What each site targets, asked once for the whole answer: the marks
    // change no row, order or page, and no later page asks the server.
    let unresolved = match dispatch.filter(|_| !grouped) {
        Some(dispatch) => super::through::mark_locations(&mut entries, dispatch, sources).await,
        None => 0,
    };
    // The hits of one line, marked alike, are one row.
    if !grouped {
        entries = enclosing::merge_lines(entries);
    }
    let context_lines = lsp_search_query::context_lines(query).filter(|_| !grouped);
    // Each row is shown as its page publishes it before the page is cut, so
    // the cut counts what it serves: its context window (a folded `self`
    // block states its sites, not their text), and a declaration or a
    // context window too long for a page as a byte window from its start.
    if let Some(context_lines) = context_lines {
        for location in entries.iter_mut().filter(|row| !enclosing::is_folded(row)) {
            apply_context_lines(location, context_lines, sources).await;
        }
    }
    let windows = if grouped {
        Vec::new()
    } else {
        byte_window::window_long_declarations(
            &mut entries,
            (budget, context_lines.is_some()),
            sources,
            security,
        )
        .await
    };
    let sizes = if grouped {
        plain_sizes(&entries)
    } else {
        enclosing::published_sizes(&entries, sources.policy())
    };
    let digests = kept::Walked::file_digests(&entries, sources).await;
    kept::Walked {
        kind: kind.to_owned(),
        provider: provider.to_owned(),
        salt: salt.map(str::to_owned),
        budget,
        grouped,
        context: context_lines.is_some(),
        locations: locations.to_vec(),
        entries,
        windows,
        sizes,
        unresolved,
        digests,
        replay: std::sync::Mutex::new(None),
    }
}

/// The page of `walked` from row `start`.
async fn page_of(
    query: &LspSearchQuery,
    sources: &mut SourceCache<'_>,
    security: &octocode_runtime_base::security::ContentSecurity,
    walked: &kept::Walked,
    start: usize,
) -> Value {
    let kept::Walked {
        kind,
        provider,
        salt,
        budget,
        grouped,
        context,
        locations,
        entries,
        windows,
        sizes,
        unresolved,
        ..
    } = walked;
    let (grouped, context, budget) = (*grouped, *context, *budget);
    // The page opens its first row's file group again: priced from there.
    let mut sizes = sizes.clone();
    if !grouped && start > 0 {
        sizes.splice(
            start..,
            enclosing::published_sizes(&entries[start..], sources.policy()),
        );
    }
    let (range, pagination, next_page) = snapshots::rest_window(
        query,
        (kind.as_str(), salt.as_deref()),
        entries,
        (budget, true),
        &sizes,
        start,
    );
    let mut page = entries[range.clone()].to_vec();
    // Which rows keep their column, read over every location of the answer
    // (sorted, so the sites of one line lie together): a pair a page
    // boundary splits keeps its columns on both pages.
    let shares_line = if grouped {
        Vec::new()
    } else {
        octocode_tools_shared::same_line::repeated(entries, range.clone(), |location| {
            (
                (
                    location.get("uri").and_then(Value::as_str),
                    location
                        .pointer("/range/start/line")
                        .and_then(Value::as_u64),
                ),
                // A folded block shares no line: its sites carry columns.
                if enclosing::is_folded(location) {
                    Some(enclosing::FOLDED)
                } else {
                    location.get("value").and_then(Value::as_str)
                },
            )
        })
    };
    let mut declaration_reads: Vec<octocode_runtime_base::response::result::Continuation> =
        Vec::new();
    let mut line_reads: Vec<Value> = Vec::new();
    let mut unsealed: Vec<byte_window::Unsealed> = Vec::new();
    // Placeholders the judged sources put in this page's quoted lines.
    let mut redacted = 0;
    let (key, rows) = if grouped {
        // Grouped by directory once the row is judged (`render::served_forms`);
        // a page counts its file summaries.
        ("files", json!(page))
    } else {
        for (location, index) in page.iter_mut().zip(range.clone()) {
            let read = match windows.get(index).cloned().flatten() {
                Some(window) => {
                    line_reads.extend(window.related);
                    unsealed.extend(window.unsealed);
                    window.read
                }
                // An explicit context window is shown as asked.
                None if context => None,
                None => cap_declaration_content(location, budget),
            };
            declaration_reads.extend(read);
        }
        let (judged, added) = judge_content(&mut page, sources, security).await;
        redacted += added;
        let files = super::scope::judged_files();
        let page = page
            .into_iter()
            .zip(judged)
            .zip(shares_line)
            .map(|((location, judged), shares_line)| {
                let mut location = public_location(location);
                enclosing::finish_folded(&mut location);
                // The numbered text is the judged lines with their numbers.
                if let (Some(judged), Some(content)) = (judged, location["value"].as_str()) {
                    files.show(judged.path(), content);
                }
                if shares_line {
                    octocode_tools_shared::same_line::mark(&mut location);
                }
                location
            })
            .collect::<Vec<_>>();
        match rows::located_files(page.clone()) {
            Some(mut files) => {
                enclosing::index_files(&mut files);
                ("files", json!(files))
            }
            // Rows that name no file are served as built: no step finishes
            // their columns, so none carries a mark.
            None => (
                "matches",
                json!(
                    page.into_iter()
                        .map(|mut row| {
                            enclosing::strip(std::slice::from_mut(&mut row));
                            if let Some(fields) = row.as_object_mut() {
                                octocode_tools_shared::same_line::take_mark(fields);
                            }
                            row
                        })
                        .collect::<Vec<_>>()
                ),
            ),
        }
    };
    let mut row = location_payload(kind, provider, key, rows, locations, pagination);
    // Sites the server could not resolve are the answer's: said on its first page.
    if start == 0 {
        octocode_runtime_base::response::paging::push_warnings(
            &mut row,
            super::through::unresolved_warning(*unresolved),
        );
    }
    if redacted > 0 {
        octocode_runtime_base::security::mark_redacted(&mut row);
    }
    offer_next_page(query, &mut row, next_page);
    // A clipped body is a partial row with its reason; the reads reach the
    // omitted lines.
    if !declaration_reads.is_empty() {
        octocode_runtime_base::response::paging::mark_partial(&mut row, DECLARATION_CLIPPED, &[]);
    }
    // One read per capped body: `readDeclaration`, `readDeclaration2`, ….
    for (index, read) in declaration_reads.into_iter().enumerate() {
        match index {
            0 => octocode_runtime_base::response::result::insert_next(
                &mut row["next"],
                octocode_contract_types::LspSearchChannel::ReadDeclaration,
                read,
            ),
            n => octocode_runtime_base::response::result::set_next(
                &mut row,
                &format!("readDeclaration{}", n + 1),
                read.build(),
            ),
        }
    }
    // A declaration no window could be cut for: partial, for its cause.
    for cause in unsealed {
        octocode_runtime_base::response::paging::mark_partial(
            &mut row,
            cause.reason,
            &[cause.warning],
        );
    }
    // The line before a windowed declaration, read whole from byte 0.
    for read in line_reads {
        octocode_runtime_base::response::result::attach_related(&mut row, read);
    }
    row
}

/// The empty row of an answer whose every location the read policy
/// withheld (outside the allowed read roots).
pub(super) fn withheld(
    query: &LspSearchQuery,
    withheld: &super::recovery::Withheld,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
) -> Value {
    empty(
        query,
        "locationsWithheld",
        Some(&format!(
            "{} location(s) outside the allowed read roots were omitted{}; add the path to ALLOWED_PATHS to read them.",
            withheld.count(),
            withheld.listed(paths)
        )),
        true,
    )
}
