//! A lean site row's place as every tool states one: its line and one-based
//! UTF-16 `column`, with `endColumn` (exclusive) and, past its line,
//! `endLine`, read off the file while it still holds the text the snapshot
//! parsed (its `sourceDigest`). A row whose file changed, or whose span is
//! in a view a read showed (no digest), keeps its byte span.
use super::*;
use octocode_runtime_base::policy::path::PathPolicy;
use std::collections::HashMap;

impl Graph {
    /// Places each site row (no node `id`, a plain UTF-8 span) of
    /// `value`'s rows by column; its byte span then goes.
    pub(super) fn place_sites(&self, value: &mut Value, paths: &PathPolicy) {
        let Some(rows) = value.get_mut("rows").and_then(Value::as_array_mut) else {
            return;
        };
        let root = PathBuf::from(self.manifest["root"].as_str().unwrap_or_default());
        let policy = paths;
        let mut texts: HashMap<String, Option<String>> = HashMap::new();
        for row in rows.iter_mut().filter_map(Value::as_object_mut) {
            if row.contains_key("id") || row.get("sourceOrigin").is_some_and(|o| o != "identity") {
                continue;
            }
            let (Some(start), Some(end), Some(digest), Some(line)) = (
                byte(row, "startByte"),
                byte(row, "endByte"),
                row.get("sourceDigest").and_then(Value::as_str),
                row.get("line").and_then(Value::as_u64),
            ) else {
                continue;
            };
            let Some(file) = site_file(row) else {
                continue;
            };
            let text = texts.entry(file.clone()).or_insert_with(|| {
                let path = root.join(&file);
                policy.validate_location(&path).ok()?;
                // Bounded as the build read it: a larger file was never
                // parsed, so it cannot hold the snapshot's text.
                let bytes = octocode_tools_shared::source::read_bounded(
                    &path,
                    crate::ast_graph::limits::LIMITS.build_bytes,
                )
                .ok()?;
                (octocode_engine::digest::sha256(&bytes) == digest)
                    .then(|| String::from_utf8(bytes).ok())
                    .flatten()
            });
            let Some(((start_line, column), (end_line, end_column))) = text
                .as_deref()
                .and_then(|text| Some((position(text, start)?, position(text, end)?)))
            else {
                continue;
            };
            if start_line != line {
                continue;
            }
            row.insert("column".into(), json!(column));
            if end_line != line {
                row.insert("endLine".into(), json!(end_line));
            }
            row.insert("endColumn".into(), json!(end_column));
            row.shift_remove("sourceRange");
        }
    }
}

/// The site's file key: its `path`, else the file of its `from` (a row
/// whose `from` is the file holding the site omits `path`).
fn site_file(row: &Map<String, Value>) -> Option<String> {
    row.get("path")
        .or_else(|| row.get("from"))
        .and_then(Value::as_str)
        .map(|key| key.split_once('#').map_or(key, |(file, _)| file).to_owned())
}

fn byte(row: &Map<String, Value>, end: &str) -> Option<usize> {
    row.get("sourceRange")?
        .get(end)?
        .as_u64()
        .and_then(|offset| usize::try_from(offset).ok())
}

/// The one-based line and one-based UTF-16 column of byte `offset` of
/// `text`; `None` off a character boundary or past the end.
fn position(text: &str, offset: usize) -> Option<(u64, u64)> {
    let before = text.get(..offset)?;
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    let count = |n: usize| u64::try_from(n).ok();
    let line = count(before.matches('\n').count())?.checked_add(1)?;
    let column = count(before.get(line_start..)?.encode_utf16().count())?.checked_add(1)?;
    Some((line, column))
}
