//! What the output gate reads of a response envelope's shape: its executable
//! calls and the runtime's own messages.

use serde_json::Value;

/// The key a static notice rides until the response stage places it.
pub const NOTICES: &str = "notices";

/// The key a measured wait rides until the response stage states it.
pub(crate) const TIMED_NOTICES: &str = "timedNotices";

/// Explicit executable calls are never inferred from a source identity object.
#[must_use]
pub fn is_call(value: &Value) -> bool {
    matches!(
        value.get("kind").and_then(Value::as_str),
        Some("continue" | "related")
    ) && value.get("tool").is_some_and(Value::is_string)
        && value.get("input").is_some_and(Value::is_object)
}

/// A call as a response serves it: its `tool` and `input`, without the
/// `kind` the runtime drops once the response is final. Only a position the
/// output schema declares a call holds one.
#[must_use]
pub fn is_served_call(value: &Value) -> bool {
    value.get("kind").is_none()
        && value.get("tool").is_some_and(Value::is_string)
        && value.get("input").is_some_and(Value::is_object)
}

/// The runtime's own messages in a response envelope, by path: each string
/// of the envelope's `warnings` and `hints`, of each row's `warnings`,
/// `hints` and the notices the stage has yet to place ([`NOTICES`],
/// [`TIMED_NOTICES`] texts), and of its `meta.diagnostics.hints`. Tool code
/// and the hint registry author them, so the output gate never judges them
/// as text of the row's file: only the pathless net, which still hides a
/// credential a message quotes from a provider or a file, and the values
/// the gate hid in a leaf about the same source.
pub(crate) fn message_paths(envelope: &Value) -> Vec<Vec<String>> {
    const WARNINGS: &str = "warnings";
    const HINTS: &str = "hints";
    let mut paths = Vec::new();
    let mut strings = |value: &Value, at: &[&str], tail: Option<&str>| {
        for (index, item) in value.as_array().into_iter().flatten().enumerate() {
            let text = tail.map_or(item, |key| &item[key]);
            if text.is_string() {
                let mut path: Vec<String> = at.iter().map(|key| (*key).to_owned()).collect();
                path.push(index.to_string());
                path.extend(tail.map(str::to_owned));
                paths.push(path);
            }
        }
    };
    for key in [WARNINGS, HINTS] {
        strings(&envelope[key], &[key], None);
    }
    for (index, row) in envelope["results"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let index = index.to_string();
        for key in [WARNINGS, HINTS, NOTICES] {
            strings(&row["data"][key], &["results", &index, "data", key], None);
        }
        strings(
            &row["data"][TIMED_NOTICES],
            &["results", &index, "data", TIMED_NOTICES],
            Some("text"),
        );
        strings(
            &row["meta"]["diagnostics"][HINTS],
            &["results", &index, "meta", "diagnostics", HINTS],
            None,
        );
    }
    paths
}
