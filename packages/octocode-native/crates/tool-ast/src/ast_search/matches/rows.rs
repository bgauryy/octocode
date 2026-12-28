//! Match rows and the diagnostics a scan reports.
use super::query::{MatchQuery, Move};
use octocode_engine::num::saturating_u32;
use octocode_engine::text::analysis::{ObservedSpan, OriginProjection, SourceDescriptors};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::response::result::Continuation;
use octocode_runtime_base::response::result::ToolError;
use octocode_runtime_base::response::source_evidence::{self, ProjectionBudget, ProjectionLimits};
use octocode_syntax::structural::{StructuralDetailedMatch, StructuralDiagnostic};
use serde_json::{Value, json};
use std::sync::Arc;

/// One match row, an object: `line`, `column` (1-based), `endLine` for a
/// multi-line match, and `value` (source text or a structural header). A
/// row cut to its head ([`WINDOWED`]) also carries `endColumn` (exclusive);
/// with `includeCaptures` every row does, and each
/// capture once in `metavarRanges`: its `text` and `line` (the engine
/// `metavars` map is a fallback for a capture without a range). A capture's
/// `column` places it and is dropped after
/// ([`super::super::placed_rows::drop_placing_positions`]): a reader reads
/// the text, never slices `value` by it.
pub(super) struct MatchRow {
    pub(super) value: Value,
    pub(super) source_descriptors: Option<Arc<SourceDescriptors>>,
    /// The matched node: its kind and where it lies.
    pub(super) node: MatchedNode,
}

/// A match's node: its kind and its `(line, column)` start and exclusive
/// end, ordered by line, then column.
#[derive(Clone, Debug)]
pub(super) struct MatchedNode {
    pub(super) kind: Option<String>,
    pub(super) start: (u32, u32),
    pub(super) end: (u32, u32),
}

impl MatchedNode {
    fn of(m: &StructuralDetailedMatch) -> Self {
        Self {
            kind: m.node_kind.clone(),
            start: (m.start_line, m.start_col),
            end: (m.end_line, m.end_col),
        }
    }
}

/// The private mark of a row that shows only the head of its node
/// ([`head_of_long`]), holding the last line (inclusive) of the text it
/// clips: the page leads to the read of its lines, `line` to that one
/// (`next.readWindow`), and the mark is dropped before the row is served
/// ([`super::super::placed_rows::drop_placing_positions`]) or priced.
pub(in crate::ast_search) const WINDOWED: &str = "windowed";

/// The head a row shows of `text` (a node's text, or its header) when it
/// holds a line too long for a row: one a read pages in bytes
/// ([`MIN_BYTE_PAGE`](octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE)),
/// which localSearch shows as a window around its hit. The head is the
/// node's own text from its start, its first line up to
/// [`MATCH_MARGIN`](octocode_tools_shared::source_view::extraction::MATCH_MARGIN)
/// bytes, the margin a localSearch window shows past a hit. `None` when
/// every line fits a row.
fn head_of_long(text: &str) -> Option<&str> {
    use octocode_tools_shared::source_view::extraction::MATCH_MARGIN;
    if !holds_long_line(text) {
        return None;
    }
    let first = text.split('\n').next().unwrap_or_default();
    let first = first.strip_suffix('\r').unwrap_or(first);
    first.get(..first.floor_char_boundary(MATCH_MARGIN))
}

/// Where a match's text ends: its last line and its exclusive 0-based end
/// column there (UTF-16 units). A node whose exclusive end is the start of a
/// later line (a `#define`, which takes its newline) ends on the line
/// before, past that line's text.
fn text_end(m: &StructuralDetailedMatch) -> (u32, u32) {
    if m.end_col > 0 || m.end_line == m.start_line {
        return (m.end_line, m.end_col);
    }
    let text = m.text.strip_suffix('\n').unwrap_or(&m.text);
    let text = text.strip_suffix('\r').unwrap_or(text);
    let (before, last) = match text.rsplit_once('\n') {
        Some((_, last)) => (0, last),
        None => (m.start_col, text),
    };
    let width = saturating_u32(last.encode_utf16().count());
    (m.end_line - 1, before.saturating_add(width))
}

/// Whether `row` states only what tells it apart: no whole range, as a row
/// with its captures does. A lean row cut to its head states its end column
/// too, beside its private clip mark.
pub(in crate::ast_search) fn is_lean(row: &serde_json::Map<String, Value>) -> bool {
    row.contains_key("clipped") || !row.contains_key("endColumn")
}

/// Whether `text` holds a line too long for a row ([`head_of_long`]).
fn holds_long_line(text: &str) -> bool {
    use octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE;
    text.split('\n').any(|line| line.len() > MIN_BYTE_PAGE)
}

/// A match's row. A row whose shown text (a lean row's header, else its
/// node's text) holds a line too long for a row, when `windows` (its file
/// can be read again), shows its head ([`head_of_long`]), clipped and
/// marked [`WINDOWED`] with the last line that text holds, and states the
/// column its node ends at, which the head does not show; a capture that
/// holds such a line states its span, which the same read delivers.
fn display_value(m: &StructuralDetailedMatch, capture_text: bool, windows: bool) -> MatchRow {
    let header = m.header.as_deref().filter(|_| !capture_text);
    let windowed = windows
        .then(|| head_of_long(header.unwrap_or(&m.text)))
        .flatten();
    let text = match (windowed, header) {
        (Some(head), _) | (None, Some(head)) => format!("{head} …"),
        (None, None) => m.text.clone(),
    };
    let (last, end_col) = text_end(m);
    // The read of a windowed row ends where its clipped text does: a
    // header's last line, else the node's.
    let shown_last = header.map_or(last, |header| {
        let breaks = u32::try_from(header.matches('\n').count()).unwrap_or(u32::MAX);
        m.start_line.saturating_add(breaks).min(last)
    });
    if !capture_text {
        // A row is an object named like the inputs that take it; a
        // multi-line match states its last line.
        let mut value = json!({
            "line": m.start_line,
            "column": octocode_runtime_base::num::one_based_column(m.start_col),
        });
        if last != m.start_line {
            value["endLine"] = json!(last);
        }
        value["value"] = json!(text);
        if header.is_some() || windowed.is_some() {
            value["clipped"] = json!(true);
        }
        if windowed.is_some() {
            value["endColumn"] = json!(octocode_runtime_base::num::one_based_column(end_col));
            value[WINDOWED] = json!(shown_last);
        }
        return MatchRow {
            source_descriptors: None,
            value,
            node: MatchedNode::of(m),
        };
    }
    use octocode_runtime_base::num::one_based_column;
    // Every expanded row states its end, so `line`, `column`, `endLine`
    // (else `line`) and `endColumn` are the `rule.range` that selects it.
    let mut value =
        json!({"line":m.start_line,"value":text,"column":one_based_column(m.start_col)});
    if m.end_line != m.start_line {
        value["endLine"] = json!(m.end_line);
    }
    value["endColumn"] = json!(one_based_column(m.end_col));
    if windowed.is_some() {
        value[WINDOWED] = json!(shown_last);
    }
    let mut ranges = serde_json::Map::new();
    for (name, values) in &m.metavar_ranges {
        let rows = values
            .iter()
            .map(|range| {
                if windowed.is_some() && holds_long_line(&range.text) {
                    // The row's read delivers the text: its span says where.
                    return json!({
                        "line":range.line,
                        "column":one_based_column(range.column),
                        "endLine":range.end_line,
                        "endColumn":one_based_column(range.end_column),
                    });
                }
                json!({
                    "text":range.text,
                    "line":range.line,
                    "column":one_based_column(range.column),
                })
            })
            .collect::<Vec<_>>();
        if !rows.is_empty() {
            ranges.insert(name.clone(), Value::Array(rows));
        }
    }
    // Capture maps are unordered; emit names sorted so output is deterministic.
    let mut captures: Vec<_> = m.metavars.iter().collect();
    captures.sort_by(|a, b| a.0.cmp(b.0));
    let mut metavars = serde_json::Map::new();
    for (name, values) in captures {
        if !ranges.contains_key(name) && !values.is_empty() {
            metavars.insert(name.clone(), json!(values));
        }
    }
    if !metavars.is_empty() {
        value["metavars"] = Value::Object(metavars);
    }
    if !ranges.is_empty() {
        value["metavarRanges"] = Value::Object(ranges);
    }
    MatchRow {
        source_descriptors: None,
        value,
        node: MatchedNode::of(m),
    }
}

/// One match's row; byte ranges, origins and digests only on request
/// (`includeProvenance`). A row of a file (`windows`; inline source has no
/// file to read again) may show only its node's head ([`display_value`]).
pub(super) fn match_value(
    matched: &StructuralDetailedMatch,
    capture_text: bool,
    (provenance, windows): (bool, bool),
    cancel: &dyn CancellationCheck,
) -> Result<MatchRow, ToolError> {
    if !provenance {
        return Ok(display_value(matched, capture_text, windows));
    }
    let descriptors = matched
        .source_descriptors
        .as_ref()
        .ok_or_else(missing_origin)?;
    let mut budget = ProjectionBudget::new(ProjectionLimits::default());
    let mut row = display_value(matched, capture_text, windows);
    put_span(
        &mut row.value,
        matched.source_span,
        matched.source_origin.as_ref(),
        descriptors,
        ("sourceRange", "sourceOrigin"),
        true,
        &mut budget,
        cancel,
    )?;
    if !capture_text && matched.header.is_some() {
        let span = matched.header_span.ok_or_else(missing_origin)?;
        put_span(
            &mut row.value,
            span,
            matched.header_origin.as_ref(),
            descriptors,
            ("headerSourceRange", "headerOrigin"),
            false,
            &mut budget,
            cancel,
        )?;
    }
    if capture_text {
        for (name, captures) in &matched.metavar_ranges {
            for (index, capture) in captures.iter().enumerate() {
                put_span(
                    &mut row.value["metavarRanges"][name][index],
                    capture.source_span,
                    capture.source_origin.as_ref(),
                    descriptors,
                    ("sourceRange", "sourceOrigin"),
                    true,
                    &mut budget,
                    cancel,
                )?;
            }
        }
    }
    row.source_descriptors = Some(Arc::clone(descriptors));
    Ok(row)
}

fn missing_origin() -> ToolError {
    ToolError::new(
        octocode_contract_types::ErrorCode::ExecutionFailed,
        "Structural evidence was not bound to its admitted source bytes.",
    )
}

fn put_span(
    row: &mut Value,
    span: ObservedSpan,
    origin: Option<&OriginProjection>,
    descriptors: &SourceDescriptors,
    keys: (&str, &str),
    digest: bool,
    budget: &mut ProjectionBudget,
    cancel: &dyn CancellationCheck,
) -> Result<(), ToolError> {
    let origin = origin.ok_or_else(missing_origin)?;
    let projected = source_evidence::project_origin(origin, budget, cancel)?;
    let encode = |error: serde_json::Error| {
        ToolError::new(
            octocode_contract_types::ErrorCode::ExecutionFailed,
            error.to_string(),
        )
    };
    row[keys.0] =
        serde_json::to_value(source_evidence::project_range(span.range)?).map_err(encode)?;
    row[keys.1] = serde_json::to_value(projected).map_err(encode)?;
    if digest {
        row["sourceDigest"] = json!(source_evidence::source_digest(
            descriptors,
            &origin.analysis_unit_id
        )?);
    }
    Ok(())
}

/// `q` moved to `to`, as a continuation bound to `snapshot`.
pub(super) fn continuation_with(
    q: MatchQuery<'_>,
    to: Move,
    snapshot: &str,
) -> Option<Continuation> {
    Some(Continuation::continued_query(q.moved(to, snapshot)?))
}

pub(super) fn diag(d: &StructuralDiagnostic) -> Value {
    octocode_tools_shared::ast_rule::diagnostic_row(d, d.path.as_deref())
}

/// `diagnostic` added to a rendered row's diagnostics.
pub(super) fn push_diagnostic(out: &mut Value, diagnostic: Value) {
    match out["diagnostics"].as_array_mut() {
        Some(diagnostics) => diagnostics.push(diagnostic),
        None => out["diagnostics"] = json!([diagnostic]),
    }
}

pub(super) fn error_diagnostic(
    diagnostics: &[StructuralDiagnostic],
) -> Option<&StructuralDiagnostic> {
    diagnostics
        .iter()
        .find(|diagnostic| diagnostic.severity == "error")
}

/// The engine diagnostic as a tool error carrying its declared wire code.
pub(super) fn diagnostic_error(diagnostic: &StructuralDiagnostic) -> ToolError {
    ToolError::new(
        super::super::errors::engine_error_code(&diagnostic.code),
        diagnostic.message.clone(),
    )
}

#[cfg(test)]
mod tests;
