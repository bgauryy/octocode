//! Shaping one location: payload sizes, reference totals, context lines,
//! declaration caps and public coordinates.
use super::*;

pub(super) fn location_payload(
    kind: &str,
    provider: &str,
    key: &str,
    rows: Value,
    locations: &[Value],
    pagination: Value,
) -> Value {
    let mut row = json!({"operation":kind});
    row[key] = rows;
    if kind == "references" {
        reference_totals(&mut row, locations);
    }
    row["lsp"] = json!({"serverAvailable":true,"provider":provider});
    row["pagination"] = pagination;
    row
}

pub(super) fn reference_totals(row: &mut Value, locations: &[Value]) {
    let total_files = locations
        .iter()
        .filter_map(|location| location.get("uri").and_then(Value::as_str))
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    // The reference total, whatever the page unit (files when grouped).
    row["matchCount"] = json!(locations.len());
    let recovered = locations
        .iter()
        .filter(|location| location.get("source").and_then(Value::as_str) == Some(RECOVERED_ALIAS))
        .count();
    if recovered > 0 {
        row["recoveredAliasReferences"] = json!(recovered);
    }
    row["matchedFiles"] = json!(total_files);
}

/// Widen a location's `content` to `context_lines` around its range, from
/// the request's source cache (one policy check, read, and line index per
/// file per request).
pub(in super::super) async fn apply_context_lines(
    location: &mut Value,
    context_lines: octocode_engine::types::SearchContext,
    sources: &mut SourceCache<'_>,
) {
    let Some(path) = location.get("uri").and_then(Value::as_str).map(uri_to_path) else {
        return;
    };
    let Some(source) = sources.get(&path).await else {
        return;
    };
    let start_line = location
        .pointer("/range/start/line")
        .and_then(Value::as_u64)
        .map_or(0, octocode_engine::num::saturating_usize);
    let range_end = location
        .pointer("/range/end/line")
        .and_then(Value::as_u64)
        .map_or(start_line, octocode_engine::num::saturating_usize);
    let end_character = location
        .pointer("/range/end/character")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let selected_end = if end_character == 0 && range_end > start_line {
        range_end - 1
    } else {
        range_end
    };
    if start_line >= source.line_count() {
        return;
    }
    let start = start_line.saturating_sub(context_lines.before as usize);
    let end = selected_end
        .saturating_add(context_lines.after as usize)
        .saturating_add(1)
        .min(source.line_count());
    location["value"] = json!(source.lines(start, end));
    // The lines of the location's own range are its selected rows; the rest
    // of the window is its context ([`number_content`]).
    location["displayRange"] = json!({
        "startLine": start + 1,
        "endLine": end,
        HIT_START: start_line + 1,
        HIT_END: selected_end + 1,
    });
}

/// Show what `page`'s rows quote of their files as each file is judged whole
/// ([`octocode_runtime_base::security::JudgedText`]). A row quotes the file at a server's
/// location, and its lines alone say nothing of the key that names a value a
/// secret (a declaration continued over lines) or of a private-key block
/// around them; each line is therefore the judged source's line, as a read
/// of it shows. Returns each row's judged source and the placeholders the
/// cuts added.
pub(in super::super) async fn judge_content(
    page: &mut [Value],
    sources: &mut SourceCache<'_>,
    security: &octocode_runtime_base::security::ContentSecurity,
) -> (
    Vec<Option<std::sync::Arc<octocode_runtime_base::security::JudgedText>>>,
    usize,
) {
    let files = super::super::scope::judged_files();
    let mut judged = Vec::with_capacity(page.len());
    let mut added = 0;
    for location in page {
        let (Some(path), Some(first), Some(content)) = (
            location.get("uri").and_then(Value::as_str).map(uri_to_path),
            location
                .pointer("/displayRange/startLine")
                .and_then(Value::as_u64)
                .and_then(|line| usize::try_from(line).ok()),
            location.get("value").and_then(Value::as_str),
        ) else {
            judged.push(None);
            continue;
        };
        let Some(source) = sources.get(&path).await else {
            judged.push(None);
            continue;
        };
        let file_path = std::path::Path::new(&path);
        let settled = std::fs::symlink_metadata(file_path)
            .ok()
            .filter(|meta| u64::try_from(source.content.len()).ok() == Some(meta.len()))
            .and_then(|meta| {
                octocode_engine::stamp::SourceStamp::settled(
                    &meta,
                    octocode_engine::stamp::settle_clock(),
                )
            });
        let text = if settled.is_some() {
            let judged_arc = octocode_tools_shared::judged_rows::judged_text_cached_at(
                &source.content,
                file_path,
                security,
            );
            files.judged_whole(file_path);
            judged_arc
        } else {
            files.judge(&source.content, file_path, |digest| {
                octocode_tools_shared::judged_rows::judged(
                    &source.content,
                    digest,
                    file_path,
                    security,
                )
            })
        };
        let mut line = first;
        let mut out = String::with_capacity(content.len());
        for record in content.split_inclusive('\n') {
            if is_omission_marker(record) {
                out.push_str(record);
                continue;
            }
            let body = record.trim_end_matches(['\n', '\r']);
            // A window cut from the view a read serves is judged already.
            if body.contains(octocode_security::REDACTION_PREFIX) {
                out.push_str(record);
            } else {
                out.push_str(&text.fragment(line, None, body).0);
                out.push_str(record.get(body.len()..).unwrap_or_default());
            }
            line += 1;
        }
        added += octocode_runtime_base::security::placeholders(&out)
            .saturating_sub(octocode_runtime_base::security::placeholders(content));
        if out != content {
            location["value"] = json!(out);
        }
        judged.push(Some(text));
    }
    (judged, added)
}

/// Whether a `content` record is an unnumbered omission marker: the bytes a
/// byte window (`byte_window`) left out before or after it.
fn is_omission_marker(record: &str) -> bool {
    record.starts_with("… ") && record.contains(" bytes omitted ")
}

/// Partial reason of a row whose declaration body was clipped to the page
/// or to its byte window.
pub(super) const DECLARATION_CLIPPED: octocode_runtime_base::response::paging::PartialReason =
    octocode_runtime_base::response::paging::PartialReason::DeclarationClipped;

/// Keep the whole lines of a location's default declaration body that its
/// row can hold within `budget` (the page the request allows), so a class
/// definition does not outgrow a page. The cut is stated by the row's
/// partial reason and the returned localFetch continuation, which reads
/// exactly the lines left out; the content itself carries no marker. A body
/// whose rest cannot be named (no source line numbers) is kept whole.
pub(in super::super) fn cap_declaration_content(
    location: &mut Value,
    budget: usize,
) -> Option<octocode_runtime_base::response::result::Continuation> {
    let content = location.get("value").and_then(Value::as_str)?;
    if content.starts_with("[content unavailable") {
        return None;
    }
    // A trailing line ending is no further line.
    let lines = content
        .strip_suffix('\n')
        .unwrap_or(content)
        .split('\n')
        .collect::<Vec<_>>();
    let start = location
        .pointer("/displayRange/startLine")
        .and_then(Value::as_u64)
        .map(octocode_engine::num::saturating_usize)?;
    let path = location
        .get("uri")
        .and_then(Value::as_str)
        .map(uri_to_path)?;
    let fits =
        |count: usize| super::byte_window::row_units(location, lines[..count].join("\n")) <= budget;
    if fits(lines.len()) {
        return None;
    }
    // The most lines that fit; the first always stays (a line too long for
    // the page was windowed by bytes before this).
    let (mut kept, mut over) = (1, lines.len());
    while over - kept > 1 {
        let middle = kept + (over - kept) / 2;
        if fits(middle) {
            kept = middle;
        } else {
            over = middle;
        }
    }
    let (from, to) = (start + kept, start + lines.len() - 1);
    let read = u64::try_from(from)
        .ok()
        .zip(u64::try_from(to).ok())
        .and_then(|window| {
            octocode_tools_shared::source_view::local_fetch_query::ranges_lead(&path, &[window])
        })
        .map(octocode_runtime_base::response::result::Continuation::continued_query)?;
    location["value"] = json!(lines[..kept].join("\n"));
    location["displayRange"]["endLine"] = json!(start + kept - 1);
    Some(read)
}

pub(in super::super) fn compact_location(value: Value) -> Value {
    let mut compact = serde_json::Map::new();
    if let Some(uri) = value.get("uri").and_then(Value::as_str) {
        compact.insert("uri".into(), json!(uri));
    }
    if let Some(range) = value.get("range") {
        compact.insert("range".into(), range.clone());
    }
    if let Some(content) = value.get("value") {
        compact.insert("value".into(), content.clone());
    }
    let display_range = value
        .get("displayRange")
        .or_else(|| value.get("display_range"))
        .and_then(normalize_display_range)
        .or_else(|| {
            let start = value.pointer("/range/start/line")?.as_u64()?;
            let end = value.pointer("/range/end/line")?.as_u64()?;
            Some(json!({ "startLine": start + 1, "endLine": end + 1 }))
        });
    if let Some(display_range) = display_range {
        compact.insert("displayRange".into(), display_range);
    }
    let is_definition = value
        .get("isDefinition")
        .or_else(|| value.get("is_definition"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if is_definition {
        compact.insert("isDefinition".into(), json!(true));
    }
    for key in ["source", "role", "importRole"] {
        if let Some(label) = value.get(key).and_then(Value::as_str) {
            compact.insert(key.into(), json!(label));
        }
    }
    Value::Object(compact)
}

/// `source` of a reference found through an aliasing import rather than
/// reported by the language server.
pub(in super::super) const RECOVERED_ALIAS: &str = "recoveredAlias";

/// The internal `displayRange` keys of a `contextLines` window: the first
/// and last line of the location's own range, the window's selected rows.
const HIT_START: &str = "hitStartLine";
const HIT_END: &str = "hitEndLine";

/// `content` as numbered rows from `start`, as localFetch reads are
/// numbered ([`numbered::push_row`]): a line of `hits` (a `contextLines`
/// window's own range, a declaration's own location) or every line when
/// there are none is a selected row (`<line>:<text>`), any other line of
/// the window a context row (`<line>-<text>`). Byte-window markers
/// ([`is_omission_marker`]) stay unnumbered.
///
/// [`numbered::push_row`]: octocode_runtime_base::response::numbered::push_row
pub(super) fn number_content(content: &str, start: u64, hits: Option<(u64, u64)>) -> String {
    use octocode_runtime_base::response::numbered::{Mark, push_row};
    let mut out = String::with_capacity(content.len() + content.len() / 8);
    let mut line = start;
    // A row's content has no final line ending, whichever page carries it.
    let content = content.strip_suffix('\n').unwrap_or(content);
    for record in content.split_inclusive('\n') {
        if is_omission_marker(record) {
            out.push_str(record);
        } else {
            let mark = match hits {
                Some((first, last)) if !(first..=last).contains(&line) => Mark::Context,
                _ => Mark::Selected,
            };
            push_row(&mut out, line, mark, record);
            line += 1;
        }
    }
    out
}

/// Public location: the one-based place (`line`, `column`, `endLine`) of
/// the symbol itself instead of the raw zero-based LSP `range` plus a
/// line-only copy. `content` carries its own line numbers, from the widened
/// window's first line when `contextLines` widened it.
pub(in super::super) fn public_location(internal: Value) -> Value {
    let Value::Object(mut internal) = internal else {
        return internal;
    };
    let range = internal.shift_remove("range");
    let window = internal.shift_remove("displayRange");
    let mut public = serde_json::Map::new();
    if let Some(uri) = internal
        .shift_remove("uri")
        .as_ref()
        .and_then(Value::as_str)
    {
        public.insert("path".into(), json!(uri_to_path(uri)));
    }
    let place = range.as_ref().and_then(public_range).or_else(|| {
        let window = window.as_ref()?;
        let mut place = json!({ "line": window.get("startLine")?.as_u64()? });
        if let Some(column) = window.get("startCharacter").and_then(Value::as_u64) {
            place["column"] = json!(column);
        }
        place_end(&mut place, window.get("endLine")?.as_u64()?);
        Some(place)
    });
    let symbol_start = place
        .as_ref()
        .and_then(|place| place.get("line"))
        .and_then(Value::as_u64);
    let symbol_end = place
        .as_ref()
        .and_then(|place| place.get("endLine"))
        .and_then(Value::as_u64)
        .or(symbol_start);
    if let Some(place) = place {
        insert_place(&mut public, place);
    }
    if let Some(content) = internal.shift_remove("value") {
        let start = window
            .as_ref()
            .and_then(|window| window.get("startLine"))
            .and_then(Value::as_u64)
            .or(symbol_start);
        match (content.as_str(), start) {
            // An unreadable file's location carries the reason, not source.
            (Some(text), Some(start))
                if !text.is_empty() && !text.starts_with("[content unavailable") =>
            {
                // One line at the row's own `line` is that line's text: its
                // number is the row's `line`, so it carries no prefix.
                let single = text.strip_suffix('\n').unwrap_or(text);
                let shown = if !single.contains('\n')
                    && !is_omission_marker(single)
                    && Some(start) == symbol_start
                {
                    single.to_owned()
                } else {
                    // A contextLines window selects its range; a declaration
                    // window selects the location's own lines and marks the
                    // lines its declaration adds around them as context, as
                    // a localFetch `ranges` + `block` read does.
                    let hits = window
                        .as_ref()
                        .and_then(|window| {
                            Some((
                                window.get(HIT_START)?.as_u64()?,
                                window.get(HIT_END)?.as_u64()?,
                            ))
                        })
                        .or_else(|| symbol_start.zip(symbol_end));
                    number_content(text, start, hits)
                };
                public.insert("value".into(), json!(shown));
            }
            _ => {
                public.insert("value".into(), content);
            }
        }
    }
    public.append(&mut internal);
    Value::Object(public)
}

pub(super) fn normalize_display_range(value: &Value) -> Option<Value> {
    let start = value
        .get("startLine")
        .or_else(|| value.get("start_line"))
        .and_then(Value::as_u64)?;
    let end = value
        .get("endLine")
        .or_else(|| value.get("end_line"))
        .and_then(Value::as_u64)?;
    let mut window = json!({ "startLine": start, "endLine": end });
    // A link's one-based declaration start column, where a byte window of a
    // long declaration line starts (`byte_window`).
    if let Some(character) = value.get("startCharacter").and_then(Value::as_u64) {
        window["startCharacter"] = json!(character);
    }
    for key in [HIT_START, HIT_END] {
        if let Some(line) = value.get(key).and_then(Value::as_u64) {
            window[key] = json!(line);
        }
    }
    Some(window)
}

#[cfg(test)]
mod numbered_content_tests;
