//! A range written as GitHub's own search writes one (`>500`, `10..50`,
//! `>=2025-01-01`, `2025-01-01..2025-02-01`) where the contract takes an
//! object of its two ends.
use serde_json::{Map, Value};

/// The ends every range of the contract declares, both inclusive: counts,
/// then times.
const COUNTS: [&str; 2] = ["min", "max"];
const TIMES: [&str; 2] = ["from", "to"];

/// How one end of a range reads its text.
type ReadEnd = fn(&str, Bound) -> Option<Value>;

/// The object `received` writes as one text where `schema` declares the two
/// ends of a range. A plain date stays one, for the end it is at to read as
/// that day's first or last instant. `None` for a text with one reading too
/// many or none: a lone value (at least, or exactly?), an end that is no
/// count or date, and a strict bound on an instant, which no inclusive end
/// states.
pub(super) fn written_range(schema: &Value, received: &Value) -> Option<Value> {
    let fields = schema.get("properties")?.as_object()?;
    let declares = |ends: [&str; 2]| {
        fields.len() == ends.len() && ends.iter().all(|end| fields.contains_key(*end))
    };
    let (names, end): ([&str; 2], ReadEnd) = if declares(COUNTS) {
        (COUNTS, count)
    } else if declares(TIMES) {
        (TIMES, time)
    } else {
        return None;
    };
    let text = received.as_str()?.trim();
    let open = |text: &str, bound| match text.trim() {
        "*" => Some(None),
        text => end(text, bound).map(Some),
    };
    let (lower, upper) = if let Some((lower, upper)) = text.split_once("..") {
        (open(lower, Bound::At)?, open(upper, Bound::At)?)
    } else if let Some(text) = text.strip_prefix(">=") {
        (Some(end(text.trim(), Bound::At)?), None)
    } else if let Some(text) = text.strip_prefix("<=") {
        (None, Some(end(text.trim(), Bound::At)?))
    } else if let Some(text) = text.strip_prefix('>') {
        (Some(end(text.trim(), Bound::Above)?), None)
    } else {
        let text = text.strip_prefix('<')?;
        (None, Some(end(text.trim(), Bound::Below)?))
    };
    let range = names
        .into_iter()
        .zip([lower, upper])
        .filter_map(|(name, end)| Some((name.to_owned(), end?)))
        .collect::<Map<_, _>>();
    (!range.is_empty()).then_some(Value::Object(range))
}

/// How an end is written: itself included, or the first value past it.
#[derive(Clone, Copy)]
enum Bound {
    At,
    Above,
    Below,
}

fn count(text: &str, bound: Bound) -> Option<Value> {
    let count = text.parse::<u64>().ok()?;
    match bound {
        Bound::At => Some(count),
        Bound::Above => count.checked_add(1),
        Bound::Below => count.checked_sub(1),
    }
    .map(Value::from)
}

/// A date or an instant, as written; a day strictly past a date as the next
/// day, or the one before.
fn time(text: &str, bound: Bound) -> Option<Value> {
    const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;
    let day = crate::civil_date::rfc3339_millis(&format!("{text}T00:00:00Z"));
    let stated = match (bound, day) {
        (Bound::At, Some(_)) => text.to_owned(),
        (Bound::At, None) => {
            crate::civil_date::parse_rfc3339(text)?;
            text.to_owned()
        }
        (Bound::Above, day) => crate::civil_date::date_millis(day?.checked_add(DAY_MILLIS)?),
        (Bound::Below, day) => crate::civil_date::date_millis(day?.checked_sub(DAY_MILLIS)?),
    };
    Some(Value::String(stated))
}

#[cfg(test)]
mod tests;
