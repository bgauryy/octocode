//! The view a reader row that leaves `view` out is served in. The contract
//! names no default: a row without `view` parses as a content form, and the
//! runtime states the view the server's minify setting
//! (`output.minifyDefault`) and the read ask for before it runs, so every
//! later step (the read, its pages, its saved
//! cursor) sees one stated view.
use octocode_runtime_base::id::ToolId;
use serde_json::Value;

/// The view stated on a row that leaves it out while the server minifies by
/// default.
pub const MINIFIED_VIEW: &str = "compact";

/// The view of a ghGetFileContent read that is never edited in place: its
/// layout goes and every comment stays, when that is smaller.
pub const AUTO_VIEW: &str = "auto";

/// States the view of a localFetch or ghGetFileContent `row` that leaves
/// `view` out:
/// - `minify` (`output.minifyDefault`): `compact` on both readers;
/// - else localFetch stays content (an edit needs exact text), and
///   ghGetFileContent gets `auto` for a whole file, `ranges` or `block`; a
///   plain `matchString` quotes a condition and stays content.
///
/// A stated view, and any other tool's row, is left as sent.
pub fn state_default_view(tool: ToolId, row: &mut Value, minify: bool) {
    if !matches!(tool, ToolId::LocalFetch | ToolId::GhGetFileContent) {
        return;
    }
    let Some(row) = row.as_object_mut() else {
        return;
    };
    if row.contains_key("view") {
        return;
    }
    let view = if minify {
        MINIFIED_VIEW
    } else if tool == ToolId::GhGetFileContent && loads_code(row) {
        AUTO_VIEW
    } else {
        return;
    };
    row.insert("view".to_owned(), Value::from(view));
}

/// A whole-file, `ranges` or `block` read, not a plain `matchString` quote.
fn loads_code(row: &serde_json::Map<String, Value>) -> bool {
    row.contains_key("ranges")
        || row.get("block") == Some(&Value::Bool(true))
        || !row.contains_key("matchString")
}

#[cfg(test)]
mod tests;
