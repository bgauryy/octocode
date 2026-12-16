//! Tag values the two line-first grammars share (hit strings,
//! [`super::hits`]; declaration strings, [`super::lines`]): a plain word
//! (`role call`, `source recoveredAlias`), source positions (`at 438:5|440`:
//! each site's line and column, `|` between sites) and a place
//! (`through Runner.run at src/r.ts:3`, `via h at 40`: a declaration's name,
//! then its line, after its file when it names one). Each writer states a
//! value only when its reader gives it back whole; any other value stays in
//! the string's `more` group.
use serde_json::{Map, Value};

/// Whether `text` is one plain word: letters, digits, `-`, `_` or `.`.
pub(super) fn plain_word(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

/// Whether `text` is all ASCII digits (a line or column number).
fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// One site as `L:C` (`L` without a column); `None` for a site that states
/// anything but its line and column.
fn position_text(site: &Map<String, Value>) -> Option<String> {
    let line = site.get("line")?.as_u64()?;
    match site.get("column") {
        Some(column) => {
            (site.len() == 2).then_some(())?;
            Some(format!("{line}:{}", column.as_u64()?))
        }
        None => (site.len() == 1).then(|| line.to_string()),
    }
}

/// The sites of `sites` (objects stating line and column alone) as
/// `L:C|L:C`; `None` for an empty list or a site with another field.
pub(super) fn positions_text(sites: &Value) -> Option<String> {
    let sites = sites.as_array().filter(|sites| !sites.is_empty())?;
    sites
        .iter()
        .map(|site| position_text(site.as_object()?))
        .collect::<Option<Vec<_>>>()
        .map(|positions| positions.join("|"))
}

/// The sites a [`positions_text`] value states.
pub(super) fn positions_of(text: &str) -> Option<Value> {
    text.split('|')
        .map(|position| {
            let mut site = Map::new();
            let (line, column) = match position.split_once(':') {
                Some((line, column)) => (line, Some(column)),
                None => (position, None),
            };
            digits(line).then_some(())?;
            site.insert("line".into(), Value::from(line.parse::<u64>().ok()?));
            if let Some(column) = column {
                digits(column).then_some(())?;
                site.insert("column".into(), Value::from(column.parse::<u64>().ok()?));
            }
            Some(Value::Object(site))
        })
        .collect::<Option<Vec<_>>>()
        .map(Value::Array)
}

/// Whether `text` can stand in a place: no tag separator, no ` at `, no
/// parenthesis, no line break.
pub(super) fn placeable(text: &str) -> bool {
    !text.is_empty()
        && !text.contains(", ")
        && !text.contains(" at ")
        && !text.contains(['(', ')', '\n', '|'])
}

/// A declaration named by `symbolName`, `line` and an optional `path`
/// (nothing else) as `NAME at N` or `NAME at PATH:N`.
pub(super) fn place_text(place: &Value) -> Option<String> {
    let place = place.as_object()?;
    let name = place
        .get("symbolName")?
        .as_str()
        .filter(|name| placeable(name))?;
    let line = place.get("line")?.as_u64()?;
    match place.get("path") {
        Some(path) => {
            (place.len() == 3).then_some(())?;
            let path = path
                .as_str()
                .filter(|path| placeable(path) && !digits(path))?;
            Some(format!("{name} at {path}:{line}"))
        }
        None => (place.len() == 2).then(|| format!("{name} at {line}")),
    }
}

/// The declaration a [`place_text`] value names.
pub(super) fn place_of(text: &str) -> Option<Value> {
    let (name, at) = text.rsplit_once(" at ")?;
    let mut place = Map::new();
    place.insert("symbolName".into(), Value::from(name));
    let (path, line) = match at.rsplit_once(':') {
        Some((path, line)) => (Some(path), line),
        None => (None, at),
    };
    digits(line).then_some(())?;
    place.insert("line".into(), Value::from(line.parse::<u64>().ok()?));
    if let Some(path) = path {
        place.insert("path".into(), Value::from(path));
    }
    Some(Value::Object(place))
}

/// The sites of a call row (`line`, `column`, one `through` shared by every
/// site or by none) as their positions and that shared place; `None` when a
/// site states anything else or the sites dispatch through different
/// declarations.
pub(super) fn call_sites_text(sites: &Value) -> Option<(String, Option<String>)> {
    let sites = sites.as_array().filter(|sites| !sites.is_empty())?;
    let through = sites.first()?.get("through");
    let mut bare = Vec::with_capacity(sites.len());
    for site in sites {
        let mut site = site.as_object()?.clone();
        (site.get("through") == through).then_some(())?;
        site.shift_remove("through");
        bare.push(Value::Object(site));
    }
    let positions = positions_text(&Value::Array(bare))?;
    let through = match through {
        Some(place) => Some(place_text(place)?),
        None => None,
    };
    Some((positions, through))
}

/// Whether a tag `value` reads as its `word`'s value (the value grammar of
/// each word above; `more` its JSON object).
pub(super) fn value_reads(word: &str, value: &str) -> bool {
    match word {
        "role" | "source" => plain_word(value),
        "at" => positions_of(value).is_some(),
        "through" | "via" => place_of(value).is_some(),
        "more" => value.starts_with('{'),
        _ => !value.is_empty() && value.split('|').all(digits),
    }
}
