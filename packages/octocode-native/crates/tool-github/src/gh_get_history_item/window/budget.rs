//! The response chars a row's windows fill: the row's share of the response
//! page, counted as the response publishes the row.

use crate::gh_get_history_item::HistoryItemRequest;
use serde_json::Value;

/// The page a call carries: the runtime's, else (direct callers, tests) the
/// constant automatic page.
pub(in crate::gh_get_history_item) fn auto_page(auto_page: Option<usize>) -> usize {
    auto_page
        .filter(|page| *page > 0)
        .unwrap_or(octocode_runtime_base::execution::RuntimeLimits::DEFAULT.auto_page_chars)
}

/// Response chars one row's patch window may fill, counted as its text
/// publishes (escaped, in UTF-16 units: the unit of `responseChars`): what
/// [`fit_patches`] left it, the row's share less everything else the row
/// publishes, else the row's whole share. An explicit `length` is honoured
/// up to that room: a larger window would only be re-sliced into response
/// `rowPart`s, more calls for the same patch text.
pub(in crate::gh_get_history_item) fn patch_room(query: &HistoryItemRequest) -> usize {
    query
        .patch_room
        .unwrap_or_else(|| auto_page(query.auto_page_chars))
        .max(1)
}

/// The row `build` shapes for `query`, its patch window fitted to the row's
/// share of the response page as the row publishes
/// ([`crate::gh_get_history_item::published_chars`]): built first with the
/// window filling the whole share, then, while the published row is over
/// its share, built again with the window's room cut by what the row is
/// over (measured on the row, so whatever the window's own count leaves out
/// of a patch row is cut too). A row whose patch rows would have to vanish
/// to fit, its skeleton and continuation alone filling the share, keeps the
/// window it has: automatic paging splits that row without loss. Each build's
/// room is smaller than the one before, so the fit ends. Shaping reads
/// nothing from the provider, so a build costs no request.
pub(in crate::gh_get_history_item) fn fit_patches<E>(
    query: &HistoryItemRequest,
    mut build: impl FnMut(&HistoryItemRequest) -> Result<Value, E>,
) -> Result<Value, E> {
    let mut fitted = query.clone();
    loop {
        let row = build(&fitted)?;
        match refit(query, &row, fitted.patch_room) {
            Some(room) => fitted.patch_room = Some(room),
            None => return Ok(row),
        }
    }
}

/// One step of [`fit_patches`] for a caller that builds its row itself: the
/// smaller room to build `row` again with, its patch window having had
/// `room` (`None`: the whole share), or `None` when the row fits its share
/// or no smaller window would make it fit.
pub(in crate::gh_get_history_item) fn refit(
    query: &HistoryItemRequest,
    row: &Value,
    room: Option<usize>,
) -> Option<usize> {
    let share = auto_page(query.auto_page_chars);
    let published = crate::gh_get_history_item::published_chars(query, row);
    if published <= share {
        return None;
    }
    let spent = patch_row_chars(row);
    if spent == 0 {
        return None;
    }
    let over = published - share;
    let room = room.unwrap_or(share).min(spent);
    (over < room).then(|| room - over)
}

/// Response chars of the patch rows `row` shows: every changed-file row
/// that shows patch text, with the comma before it, as the window counts
/// them.
fn patch_row_chars(row: &Value) -> usize {
    match row {
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| match (key.as_str(), value) {
                ("files", Value::Array(files)) => files
                    .iter()
                    .filter(|file| {
                        file.get("patch")
                            .and_then(Value::as_str)
                            .is_some_and(|patch| !patch.is_empty())
                    })
                    .map(|file| octocode_engine::json_size::utf16_units(file).unwrap_or(0) + 1)
                    .sum(),
                _ => patch_row_chars(value),
            })
            .sum(),
        Value::Array(items) => items.iter().map(patch_row_chars).sum(),
        _ => 0,
    }
}

/// Characters of a workflow job's log window: a share of the row's page.
/// The log row is not yet fitted by its published size as patch rows are
/// ([`fit_patches`]); its window keeps this share and leaves the rest to the
/// row's ids, its page block, its continuation and the log's escapes.
const LOG_SHARE: (usize, usize) = (4, 5);

/// The log window of one workflow job row.
pub(in crate::gh_get_history_item) fn log_window(auto_page_chars: Option<usize>) -> usize {
    let page = auto_page(auto_page_chars);
    let (num, den) = LOG_SHARE;
    (page * num / den).max(1)
}
