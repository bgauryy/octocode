//! The one paging rule of a list answer: a page ends at `limit` rows or at
//! the response budget, whichever comes first, on every surface. The budget
//! is the row's share of the response page: the answer is measured as the
//! response delivers it (inside its result row, each continuation as the
//! issued cursor call), so a page holds every whole row that fits, the cut
//! rows stay reachable through `next`, and `pagination.total` still counts
//! the whole set. The shared response pager delivers declared sibling
//! evidence arrays that keep the first row above its response budget.
use super::*;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::id::ToolId;

mod inspectors;
mod object;
mod parse_assessment;
mod primitives;
mod recipient;
mod sizer;

use sizer::LeanUtf16Sizer;

fn chars(value: &Value) -> usize {
    octocode_engine::json_size::utf16_units_or(value, usize::MAX)
}

/// Response chars around one row's `data`: the envelope and the row's own
/// wrapper (`{"index":…,"data":…}`), measured with empty data.
fn frame_chars() -> usize {
    let frame = octocode_runtime_base::response::rows::envelope(
        ToolId::GraphQuery,
        vec![octocode_runtime_base::response::rows::result_row(
            0,
            json!({}),
            None,
        )],
    );
    // The empty `data` is `{}`, which the answer replaces.
    chars(&frame).saturating_sub(2)
}

/// An answer's size as the response delivers it: inside its result row, with
/// each continuation it states as the call publication puts in its place
/// (`next.<channel>`, an issued cursor of the published width).
fn size(output: &GraphOutput) -> usize {
    let size = chars(&output.value).saturating_add(frame_chars());
    size.saturating_add(next_chars(output))
}

fn next_chars(output: &GraphOutput) -> usize {
    if output.next.is_empty() {
        return 0;
    }
    let next = output
        .next
        .iter()
        .map(|(channel, _)| {
            let call = octocode_runtime_base::response::result::Continuation::cursor(
                ToolId::GraphQuery.as_str(),
                octocode_runtime_base::response::cursor::issued::placeholder(),
            );
            (channel.name(), call)
        })
        .collect::<Map<_, _>>();
    // `,"next":{…}` after the answer's last field.
    chars(&json!({ "next": next })).saturating_sub(2) + 1
}

impl Graph {
    /// Cuts a list answer's rows to the response budget: the largest prefix
    /// (at least one row, so a walk always moves) whose whole answer, its
    /// `sourceEvidence` closure and `next` included, fits.
    pub(super) fn fit_page(
        &self,
        output: &mut GraphOutput,
        options: &QueryOptions,
        cancel: &dyn CancellationCheck,
    ) -> Result<(), GraphOutput> {
        let Some(budget) = self.page_budget else {
            return Ok(());
        };
        let Some(total) = output.value["pagination"]["total"].as_u64() else {
            return Ok(());
        };
        let mut delivered = size(output);
        if delivered <= budget {
            return Ok(());
        }
        let mut rows = match output.value.get_mut("rows") {
            Some(Value::Array(rows)) if rows.len() > 1 => std::mem::take(rows),
            _ => return Ok(()),
        };
        let total = octocode_engine::num::saturating_usize(total);
        // The window already fits its row budget. Without a source closure or
        // cycle previews only the suffix, pagination and next calls can change.
        if output.value.get("sourceEvidence").is_none()
            && !output
                .next
                .iter()
                .any(|(channel, _)| matches!(channel, Channel::Cycle(_)))
        {
            let header = |out: &GraphOutput| chars(&out.value["pagination"]) + next_chars(out);
            let mut previous_header = header(output);
            while rows.len() > 1
                && delivered > budget
                && let Some(removed) = rows.pop()
            {
                cancel
                    .check()
                    .map_err(|message| GraphOutput::error(ErrorCode::Cancelled, message))?;
                settle_count(output, options, total, rows.len(), Vec::new());
                let current_header = header(output);
                delivered = delivered - previous_header - chars(&removed) - 1 + current_header;
                previous_header = current_header;
            }
            output.value["rows"] = Value::Array(rows);
            return Ok(());
        }
        let mut page = |keep: usize| -> Result<usize, GraphOutput> {
            output.value["rows"] = Value::Array(rows[..keep].to_vec());
            settle(output, options, total);
            if let Some(object) = output.value.as_object_mut() {
                object.remove("sourceEvidence");
            }
            self.close_sources(output, cancel)?;
            Ok(size(output))
        };
        // The answer grows with every kept row: bisect for the last fit.
        let (mut fits, mut over) = (1, rows.len());
        while fits + 1 < over {
            let middle = fits + (over - fits) / 2;
            if page(middle)? <= budget {
                fits = middle;
            } else {
                over = middle;
            }
        }
        page(fits)?;
        Ok(())
    }
}

/// A window's budget: the characters its rows may take, each row counted as
/// the answer delivers it. The lean view ([`super::lean::project`]) drops
/// plain provenance after the window, so a lean answer counts its rows lean;
/// counting them whole would stop the window at a fraction of the page.
#[derive(Clone, Copy, Debug)]
pub(super) struct RowBudget {
    pub(super) chars: usize,
    lean: bool,
    /// The page states once a value every row shares ([`super::shape`]):
    /// a row is counted without the values it may share.
    shared: bool,
}

impl RowBudget {
    /// The budget of a page whose rows state shared values once.
    pub(super) const fn sharing(self) -> Self {
        Self {
            shared: true,
            ..self
        }
    }

    /// Characters `row` takes once the answer states its file and name by
    /// its `id`, places a site by column ([`Graph::place_sites`]) and, on a
    /// sharing page, states shared values once: what [`Self::delivered`]
    /// counts, less what those leave out. A shared value and a site column
    /// are counted at their least (every value shared, a one-digit column):
    /// a page that cannot share them, or a wider column, is cut to its
    /// budget by [`Graph::fit_page`].
    pub(super) fn delivered_value(self, row: &Value) -> usize {
        let whole = self.delivered(row);
        let Some(fields) = row.as_object() else {
            return whole;
        };
        let pair = |key: &str| {
            fields.get(key).map_or(0, |value| {
                // `"key":value` and the comma beside it.
                key.encode_utf16().count() + 4 + chars(value)
            })
        };
        let (path, name) = super::shape::named_by_its_id(fields);
        let mut saved = usize::from(path) * pair("path") + usize::from(name) * pair("symbolName");
        if self.shared {
            saved += super::shape::SHARED
                .iter()
                .map(|key| pair(key))
                .sum::<usize>();
        }
        let placed = self.lean
            && !fields.contains_key("id")
            && fields.get("sourceRange").is_some_and(Value::is_object)
            && fields.get("sourceDigest").is_some_and(Value::is_string)
            && fields
                .get("sourceOrigin")
                .is_none_or(|origin| origin.is_null() || origin == "identity");
        if placed {
            // `"column":1,"endColumn":1` and its comma in place of the span.
            saved += pair("sourceRange").saturating_sub(25);
        }
        whole.saturating_sub(saved)
    }

    /// Characters `row` takes in the delivered answer.
    pub(super) fn delivered(self, row: &impl serde::Serialize) -> usize {
        if !self.lean {
            return octocode_engine::json_size::utf16_units_or(row, usize::MAX);
        }
        if let Some(units) = lean_utf16_units(row) {
            return units;
        }
        let Ok(mut row) = serde_json::to_value(row) else {
            return usize::MAX;
        };
        super::lean::project(&mut row);
        chars(&row)
    }
}

impl Graph {
    /// The budget a list answer's window counts its rows against.
    pub(super) fn row_budget(&self) -> Option<RowBudget> {
        self.page_budget.map(|chars| RowBudget {
            chars,
            lean: self.compact_provenance,
            shared: false,
        })
    }
}

/// Computes the exact UTF-16 JSON serialized unit count of `row` after
/// [`super::lean::project`] without allocating an intermediate `serde_json::Value`.
pub(super) fn lean_utf16_units(row: &impl serde::Serialize) -> Option<usize> {
    row.serialize(LeanUtf16Sizer { project: true })
        .ok()
        .map(|measured| measured.units)
}

#[cfg(test)]
mod tests;
