//! Fields as words: the small texts every layout of a reply is made of.
use super::printable::one_line;
use serde_json::{Map, Value};

/// The name of a listing entry (`<name>[/][ (<fields>)]`). The fields never
/// contain ` (`, so the last ` (` of an entry ending in `)` opens them.
pub(super) fn entry_name(entry: &str) -> &str {
    entry
        .strip_suffix(')')
        .and_then(|fields| fields.rsplit_once(" ("))
        .map_or(entry, |(name, _)| name)
}

/// Whether `fields` is a page state: it places a page (`offset`) and states
/// nothing but a page's own facts.
pub(super) fn is_page(fields: &Map<String, Value>) -> bool {
    fields.contains_key("offset")
        && fields.keys().all(|key| {
            matches!(
                key.as_str(),
                "unit" | "offset" | "length" | "total" | "oversized"
            )
        })
}

/// A page state ([`is_page`]) in the one form every page
/// prints in, whichever fields it states. A page that states where it
/// starts prints its place: `lines 166-247 of 247`, or `lines 166-247`
/// without a total, so no number reads as "delivered so far". A page that
/// states no offset prints its count (`10 of 37 lines`, `10 lines this
/// page` without a total, `total 37 lines` without a length), and an empty
/// page `0 of 37 lines after 20`. Any other field follows as words. A unit
/// names the numbers, so without one they print bare. Whether more follows
/// is the reply's `next` to say. `None` for any other object.
fn page(fields: &Map<String, Value>) -> Option<String> {
    if !is_page(fields) {
        return None;
    }
    let mut rest = fields.clone();
    let length = take_count(&mut rest, "length");
    let total = take_count(&mut rest, "total");
    let offset = take_count(&mut rest, "offset");
    let unit = match rest.get("unit") {
        Some(Value::String(unit)) => Some(one_line(unit).to_string()),
        _ => None,
    };
    if unit.is_some() {
        rest.shift_remove("unit");
    }
    let mut parts = vec![page_place(unit.as_deref(), offset, length, total)];
    parts.retain(|part| !part.is_empty());
    if !rest.is_empty() {
        parts.push(words(&rest));
    }
    Some(parts.join(" "))
}

/// The numbers of a page state as one phrase (see [`page`]): the place form
/// when `offset` and a non-empty `length` are stated, else the count form.
fn page_place(
    unit: Option<&str>,
    offset: Option<u64>,
    length: Option<u64>,
    total: Option<u64>,
) -> String {
    let named = |numbers: String| match unit {
        Some(unit) => format!("{numbers} {unit}"),
        None => numbers,
    };
    if let (Some(offset), Some(length)) = (offset, length.filter(|length| *length > 0)) {
        let range = format!("{}-{}", offset + 1, offset + length);
        let range = match unit {
            Some(unit) => format!("{unit} {range}"),
            None => range,
        };
        return match total {
            Some(total) => format!("{range} of {total}"),
            None => range,
        };
    }
    let mut out = match (length, total) {
        (Some(length), Some(total)) => named(format!("{length} of {total}")),
        // A length with no total is this page's size, said so.
        (Some(length), None) => format!("{} this page", named(length.to_string())),
        (None, Some(total)) => named(format!("total {total}")),
        (None, None) => String::new(),
    };
    // Offset 0 is the reading without `after`.
    if let Some(offset) = offset.filter(|offset| *offset > 0) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&format!("after {offset}"));
    }
    out
}

/// The whole number `fields` states under `key`, taken out of them; any
/// other value stays, to print as words.
fn take_count(fields: &mut Map<String, Value>, key: &str) -> Option<u64> {
    let count = fields.get(key)?.as_u64()?;
    fields.shift_remove(key);
    Some(count)
}

/// Fields as words: `key value` for a scalar (`key true`, `key false`) or a list of
/// scalars, `next.<value>` for a `readHits` channel reference, `key (words)` for a
/// nested object, a page block as its count ([`page`]); JSON only for a list of
/// objects or lists.
pub(super) fn words(fields: &Map<String, Value>) -> String {
    if let Some(page) = page(fields) {
        return page;
    }
    fields
        .iter()
        .map(|(key, value)| {
            let sep = if key
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_digit() || b == b'-')
            {
                ":"
            } else {
                " "
            };
            match value {
                Value::String(text)
                    if key == "readHits"
                        && text
                            .strip_prefix("readHits")
                            .is_some_and(|suffix| suffix.bytes().all(|b| b.is_ascii_digit())) =>
                {
                    format!("next.{text}")
                }
                Value::String(text) => format!("{key}{sep}{}", one_line(text)),
                Value::Object(inner) if inner.is_empty() => format!("{key} {{}}"),
                Value::Object(inner) => match page(inner) {
                    Some(page) => format!("{key}{sep}{page}"),
                    None => format!("{key} ({})", words(inner)),
                },
                Value::Array(items)
                    if items
                        .iter()
                        .all(|item| !item.is_object() && !item.is_array()) =>
                {
                    let items: Vec<String> = items
                        .iter()
                        .map(|item| {
                            item.as_str().map_or_else(
                                || item.to_string(),
                                |item| one_line(item).into_owned(),
                            )
                        })
                        .collect();
                    format!("{key}{sep}{}", items.join(","))
                }
                other => format!("{key}{sep}{other}"),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
