//! A plain date (`2026-03-31`) where a range's end takes a date-time: that
//! UTC day, from its first instant as `from` to its last as `to`, so a range
//! holds both days it names. GitHub's own search reads dates so. No field is
//! listed: the reading is any end of a time range whose schema refuses the
//! date and takes its date-time. A date the calendar lacks stays as sent.

use serde_json::Value;

use crate::contracts::validate::pattern_matches;

/// The two ends every time range of the contract declares, and the time of
/// day a plain date there means. The last instant is the last one a file's
/// time can hold; GitHub keeps whole seconds and reads it as the day's end.
const ENDS: [(&str, &str); 2] = [("from", "T00:00:00Z"), ("to", "T23:59:59.999999999Z")];

/// The date-time the plain date `received` means at the end `field` of a time
/// range, when `schema` refuses the one and takes the other.
pub(super) fn whole_day(field: &str, schema: &Value, received: &Value) -> Option<Value> {
    let date = received.as_str().filter(|text| text.len() == 10)?;
    let (_, time) = ENDS.iter().find(|(end, _)| *end == field)?;
    let instant = format!("{date}{time}");
    crate::civil_date::parse_rfc3339(&instant)?;
    let pattern = schema.get("pattern")?.as_str()?;
    (!pattern_matches(pattern, date) && pattern_matches(pattern, &instant))
        .then_some(Value::String(instant))
}

#[cfg(test)]
mod tests;
