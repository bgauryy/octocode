//! What a result row has left, as its page facts state it: whether the rest
//! is bounded by the row's own request, so an automatic reply that holds it
//! within two pages is returned whole (`page_model::bounded_page`).
use serde_json::{Map, Value};

/// Walks that reach past what the row's request named: the rest of a scan
/// that stopped early, a wider scan.
const SCANS: [&str; 2] = ["continueWalk", "expandScan"];
/// Members a source read states when its lines are a transformed view of
/// the source (an outline, minified text) rather than the source's own.
const VIEWS: [&str; 2] = ["view", "minified"];

/// Whether what the native result `row` has left is bounded by its own
/// request and stated in full by its page facts: the row runs no open-ended
/// scan, and every page block it states counts the whole of what it pages.
///
/// - Its own `pagination`, when present, is a window over the source's own
///   lines that states its `total`: the reader states a window's total only
///   when it is narrower than its source (a whole source states its size as
///   `totalLines`), so the window is the selection the request named
///   (`ranges`, a matched span) and `total` says how much of it is left. A
///   transformed view of the source (`VIEWS`: an outline of the whole
///   file) and a byte window state their own or the source's size, and a
///   page that counts a list (`items`, `files`, `matches`) is a page of a
///   scan: none is bounded by the request.
/// - Each named section's block (`sectionPagination`) states an exact
///   `total` (`countScope` absent or `complete`): one item's requested
///   sections, each counted whole.
/// - It carries no scan walk (`SCANS`).
///
/// A row that states no page block at all states nothing of its remainder,
/// so it is not bounded: the one-page rule keeps it.
#[must_use]
pub fn bounded(row: &Value) -> bool {
    let Some(fields) = row.as_object() else {
        return false;
    };
    if fields
        .get("next")
        .and_then(Value::as_object)
        .is_some_and(|next| SCANS.iter().any(|walk| next.contains_key(*walk)))
    {
        return false;
    }
    let mut stated = false;
    if let Some(block) = fields.get("pagination") {
        let own_lines = VIEWS.iter().all(|view| !fields.contains_key(*view));
        if !(own_lines && block.as_object().is_some_and(selection_window)) {
            return false;
        }
        stated = true;
    }
    if let Some(sections) = fields.get("sectionPagination") {
        let Some(sections) = sections.as_object() else {
            return false;
        };
        for block in sections.values() {
            if !block.as_object().is_some_and(counted_whole) {
                return false;
            }
            stated = true;
        }
    }
    stated
}

/// A line window over a selection, which states how many lines it holds.
fn selection_window(block: &Map<String, Value>) -> bool {
    block.get("unit").and_then(Value::as_str) == Some("lines") && counted_whole(block)
}

/// A block that states the exact size of what it pages.
fn counted_whole(block: &Map<String, Value>) -> bool {
    block.get("total").is_some_and(Value::is_u64)
        && block
            .get("countScope")
            .is_none_or(|scope| scope == "complete")
}

#[cfg(test)]
mod tests;
