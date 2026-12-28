//! Observed diagnostic health, separate from server readiness and binding.
use super::failure::mark_anchor_line_errors;
use super::quoted::DeclaringFiles;
use super::source::SourceCache;
use super::{Op, lsp_search_query};
use octocode_contract_types::{LspDocumentOperation, LspSearchQuery};
use octocode_runtime_base::security::ContentSecurity;
use serde_json::{Value, json};

pub(super) fn annotate_diagnostics(
    row: &mut Value,
    query: &LspSearchQuery,
    report: Option<&Value>,
    anchor_line: u32,
) {
    if !row.is_object() || row.get("status").and_then(Value::as_str) == Some("error") {
        return;
    }
    let Some(items) = report else {
        context(row)["diagnostics"] = json!("unavailable");
        return;
    };
    let mut error_count = 0usize;
    let mut anchor_errors = 0usize;
    let mut first_anchor = None;
    let line = u64::from(anchor_line);
    for item in super::render::items(items) {
        if item.get("severity").and_then(Value::as_str) != Some("error") {
            continue;
        }
        error_count += 1;
        let start = item.get("line").and_then(Value::as_u64);
        let end = super::locations::place_last_line(item);
        if matches!((start, end), (Some(start), Some(end)) if start <= line && line <= end) {
            anchor_errors += 1;
            first_anchor.get_or_insert(item);
        }
    }
    let assessment = context(row);
    assessment["diagnostics"] = json!(if error_count == 0 {
        "noErrorsReported"
    } else {
        "errors"
    });
    assessment["errorCount"] = json!(error_count);
    assessment["anchorErrorCount"] = json!(anchor_errors);
    // A resolved point lookup is complete even when an unrelated diagnostic
    // could hide members of a list. Keep the counts visible in both cases.
    let resolved = matches!(
        lsp_search_query::op(query),
        Op::Definition | Op::TypeDefinition | Op::Hover
    ) && row.get("status").is_none();
    if error_count == 0 || (anchor_errors == 0 && resolved) {
        return;
    }
    if let Some(first) = first_anchor
        && row.get("status").and_then(Value::as_str) == Some("empty")
    {
        mark_anchor_line_errors(row, first, anchor_line, anchor_errors - 1);
    } else {
        octocode_runtime_base::response::paging::mark_partial(
            row,
            octocode_runtime_base::response::paging::PartialReason::DocumentAnalysisErrors,
            &[format!(
                "{} in this document may hide uses elsewhere. Coverage is incomplete.",
                octocode_engine::text::counted(
                    error_count,
                    "error diagnostic",
                    "error diagnostics"
                )
            )],
        );
    }
    attach_diagnostics(row, query);
}

/// [`annotate_diagnostics`] of the file and one-based line `at`, for a row
/// that may quote the report: an empty one's warning names the first error,
/// so the messages are judged first ([`DeclaringFiles`]).
pub(super) async fn annotate_judged(
    row: &mut Value,
    query: &LspSearchQuery,
    mut report: Option<Value>,
    at: (&str, u32),
    (sources, security): (&mut SourceCache<'_>, &ContentSecurity),
) {
    let quotes = row.get("status").and_then(Value::as_str) == Some("empty");
    if let Some(report) = report
        .as_mut()
        .filter(|report| quotes && !super::render::items(report).is_empty())
    {
        let mut files = DeclaringFiles::of(at.0, sources, security).await;
        let unknown = files.mask_diagnostics(report, sources).await;
        annotate_diagnostics(row, query, Some(report), at.1);
        files.settle(row, unknown);
    } else {
        annotate_diagnostics(row, query, report.as_ref(), at.1);
    }
}

pub(super) fn context(row: &mut Value) -> &mut Value {
    if !row["lsp"].is_object() {
        row["lsp"] = json!({});
    }
    if !row["lsp"]["analysisContext"].is_object() {
        row["lsp"]["analysisContext"] = json!({});
    }
    &mut row["lsp"]["analysisContext"]
}

fn attach_diagnostics(row: &mut Value, query: &LspSearchQuery) {
    let Some(path) = lsp_search_query::path(query) else {
        return;
    };
    let Some(diagnostic) =
        lsp_search_query::document_lead(LspDocumentOperation::Diagnostic, path, Some(query))
    else {
        return;
    };
    octocode_runtime_base::response::result::attach_related(
        row,
        octocode_runtime_base::response::result::Continuation::related_query(diagnostic).build(),
    );
}

#[cfg(test)]
mod tests;
