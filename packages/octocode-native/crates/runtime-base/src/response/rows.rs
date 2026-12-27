//! Stable indexed result rows, with explicit coverage and guidance.
mod envelope;
mod recovery;
mod restart;
pub use envelope::{envelope, placeholders_per_row, warn_redacted_rows};
pub(crate) use recovery::attach_diagnostics;
pub use recovery::{
    ANONYMOUS_RATE_LIMIT_HINT, CANCELLED_HINT, GITHUB_AUTH_RECOVERY_HINT, GITHUB_LOGIN_COMMAND,
    GITHUB_TOKEN_GUIDE, LARGE_SOURCE_HINT, WRITE_ACCESS_HINT, attach_error_hint, error_code_hint,
    finish_error_row, note_error_hint,
};
pub use restart::require_restart;
use serde_json::{Value, json};

/// The shared response boundary for both agent replies and nested source
/// reads. Whole-source judgments are reused; every other key and string is
/// screened before paging, rendering, caching or provider forwarding.
pub fn seal<E>(
    tool: crate::id::ToolId,
    rows: Vec<Value>,
    judged: &crate::security::JudgedLeaves,
    own: &crate::security::Admitted,
    security: &crate::security::ContentSecurity,
    pii: crate::security::Pii,
    check: impl Fn() -> Result<(), E>,
) -> Result<crate::security::Sanitized, E> {
    let envelope = envelope(tool, rows);
    let (mut sealed, walked) = security.seal_counted(envelope, judged, own, pii, check)?;
    let before = walked.placeholders;
    sealed.edit(|value| {
        if walked.changed {
            warn_redacted_rows(value, &before);
        } else {
            // Nothing was replaced: each row holds what it held.
            envelope::flag_redacted_rows(value, &before, &before);
        }
    });
    Ok(sealed)
}

#[derive(Default)]
pub struct RowParts {
    pub diagnostics: crate::response::result::ToolDiagnostics,
}

pub fn finish_row(index: usize, data: Value, status: Option<&str>, parts: RowParts) -> Value {
    let mut row = result_row(index, data, status);
    attach_diagnostics(&mut row, parts.diagnostics);
    row
}

pub fn result_row(index: usize, mut data: Value, status: Option<&str>) -> Value {
    if let Some(status) = status
        && data.get("status").and_then(Value::as_str) == Some(status)
        && let Some(data) = data.as_object_mut()
    {
        data.remove("status");
    }
    finish_error_row(&mut data);
    lead_with_error_identity(&mut data);
    let mut row = json!({"index":index,"data":data});
    if let Some(status) = status {
        row["status"] = json!(status);
    }
    row
}

/// Keys an error row states first, in this order: the shape of every error
/// row, whichever tool or layer built it.
const ERROR_LEAD: [&str; 3] = ["errorCode", "errorClass", "error"];

/// Reorders an error row's `data` so [`ERROR_LEAD`] come first and the rest
/// keep their order.
fn lead_with_error_identity(data: &mut Value) {
    let Some(map) = data.as_object_mut() else {
        return;
    };
    if !map.contains_key(ERROR_LEAD[0]) {
        return;
    }
    let mut ordered = serde_json::Map::with_capacity(map.len());
    for key in ERROR_LEAD {
        if let Some(value) = map.remove(key) {
            ordered.insert(key.to_owned(), value);
        }
    }
    ordered.extend(std::mem::take(map));
    *map = ordered;
}

#[cfg(test)]
mod tests;
