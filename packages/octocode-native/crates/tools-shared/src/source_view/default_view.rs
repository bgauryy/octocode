//! The view a reader row that leaves `view` out is served in. The contract
//! names no default: a row without `view` parses as a content form, and the
//! runtime states the server's minify setting (`output.minifyDefault`) on it
//! before it runs, so every later step (the read, its pages, its saved
//! cursor) sees one stated view.
use octocode_runtime_base::id::ToolId;
use serde_json::Value;

/// The view stated on a row that leaves it out while the server minifies by
/// default; with minifying off the row stays the content form it parsed as.
pub const MINIFIED_VIEW: &str = "compact";

/// States the minify setting's view on a localFetch or ghGetFileContent
/// `row` that leaves `view` out: `compact` when `minify`, else nothing (the
/// row is already a content read). A stated view, and any other tool's row,
/// is left as sent.
pub fn state_default_view(tool: ToolId, row: &mut Value, minify: bool) {
    if !minify || !matches!(tool, ToolId::LocalFetch | ToolId::GhGetFileContent) {
        return;
    }
    if let Some(row) = row.as_object_mut()
        && !row.contains_key("view")
    {
        row.insert("view".to_owned(), Value::from(MINIFIED_VIEW));
    }
}

#[cfg(test)]
mod tests;
