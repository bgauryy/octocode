//! Observed diagnostic health, separate from server readiness and binding.
use super::failure::mark_anchor_line_errors;
use super::{Op, lsp_search_query};
use octocode_contract_types::{LspDocumentOperation, LspSearchQuery};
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
