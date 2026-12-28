//! The `fields` row pick of the search tools and row `next`/warning helpers.
use octocode_runtime_base::response::paging::push_warnings;
use serde_json::{Value, json};

/// `fields` row pick (gh `--json a,b`): the row's `id` keys, then the
/// picked keys in request order, so a picked row stays readable (its
/// number, sha, owner+repo or path). No pick, or a row that is not an
/// object, passes through whole; a key the row lacks stays absent.
pub fn pick_fields(row: Value, id: &[&str], fields: &[String]) -> Value {
    let Value::Object(map) = row else {
        return row;
    };
    if fields.is_empty() {
        return Value::Object(map);
    }
    let mut picked = serde_json::Map::new();
    for key in id.iter().copied().chain(fields.iter().map(String::as_str)) {
        if !picked.contains_key(key)
            && let Some(value) = map.get(key)
        {
            picked.insert(key.to_owned(), value.clone());
        }
    }
    Value::Object(picked)
}

/// A generated `fields` list as plain key names.
pub fn field_names<T: ToString>(fields: &[T]) -> Vec<String> {
    fields.iter().map(ToString::to_string).collect()
}

/// Makes the row's `next` an object (an empty one when absent), so leads
/// can be added by name.
pub fn ensure_calls(value: &mut Value) {
    if !value.get("calls").is_some_and(Value::is_object) {
        value["calls"] = json!({});
    }
}

/// Puts one per-call warning first in a row's `warnings` (a rename the
/// rest of the row's warnings follow from).
pub fn push_warning_front(value: &mut Value, warning: String) {
    match value.get_mut("warnings").and_then(Value::as_array_mut) {
        Some(warnings) => warnings.insert(0, json!(warning)),
        None => value["warnings"] = json!([warning]),
    }
}

/// States the time a call spent held by a GitHub limit before its sends, one
/// warning per kind of wait: latency the limit caused, not the tool
/// ([`octocode_github::RequestContext::client_waits`]). Routine spacing is
/// no wait it names, and a call held by nothing adds nothing. Every GitHub
/// tool's row passes through here once, from the runtime's one dispatch.
pub fn disclose_client_waits(value: &mut Value, waits: &[octocode_github::ClientWait]) {
    use octocode_github::ClientWaitKind;
    for wait in waits.iter().rev() {
        let cause = match wait.kind {
            ClientWaitKind::QuotaPacing => "GitHub's rate-limit quota to reset",
            ClientWaitKind::SecondaryLimit => "a GitHub secondary rate-limit cooldown to end",
            ClientWaitKind::Retry => "a retry of a failed GitHub request",
            ClientWaitKind::Spacing => continue,
        };
        let seconds = u64::try_from(wait.ms).unwrap_or_default().div_ceil(1000);
        push_warning_front(value, format!("Waited {seconds}s for {cause}."));
    }
}

/// The one `fields` path of the search tools: picks `value[rows]` (each row
/// keeps its `id` keys) and names picked non-`id` keys no row carries. An
/// `id` key is kept whenever a row has it, so a pick of one changes nothing,
/// and one no row has is a flag at its default (`lineResolved`, `alsoAt`).
pub fn pick_rows(value: &mut Value, rows: &str, id: &[&str], fields: &[String]) {
    if fields.is_empty() {
        return;
    }
    let Some(listed) = value.get_mut(rows).and_then(Value::as_array_mut) else {
        return;
    };
    let carried = carried_keys(listed, id);
    let absent = fields
        .iter()
        .filter(|key| {
            !id.contains(&key.as_str()) && !listed.iter().any(|row| row.get(key.as_str()).is_some())
        })
        .cloned()
        .collect::<Vec<_>>();
    for row in listed.iter_mut() {
        *row = pick_fields(std::mem::take(row), id, fields);
    }
    // Picked `fields` no row carries (a value these rows lack): the call
    // still answers, and the warning names the other keys the rows carry
    // before the pick (not the ones returned: those are only the picked).
    if !listed.is_empty() && !absent.is_empty() {
        let absent = absent.join(", ");
        let warning = if carried.is_empty() {
            format!("No row has {absent}.")
        } else {
            format!(
                "No row has {absent}; other fields to pick: {}.",
                carried.join(", ")
            )
        };
        push_warnings(value, [warning]);
    }
}

/// The default row of a search tool: without a `fields` pick, each row of
/// `value[rows]` drops its `detail` keys (secondary facts: people, dates,
/// labels, counts) and keeps what names it and answers the search. A `fields`
/// pick names any of them back ([`pick_rows`]), so a row carries its
/// identity and exactly what the caller asked for.
pub fn lean_rows(value: &mut Value, rows: &str, detail: &[&str], fields: &[String]) {
    if !fields.is_empty() {
        return;
    }
    let listed = value.get_mut(rows).and_then(Value::as_array_mut);
    for row in listed.into_iter().flatten() {
        if let Some(row) = row.as_object_mut() {
            row.retain(|key, _| !detail.contains(&key.as_str()));
        }
    }
}

/// The keys beside `id` that some row carries, in first-seen order.
fn carried_keys(rows: &[Value], id: &[&str]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for key in rows
        .iter()
        .filter_map(Value::as_object)
        .flat_map(|row| row.keys())
    {
        if !id.contains(&key.as_str()) && !keys.contains(key) {
            keys.push(key.clone());
        }
    }
    keys
}

#[cfg(test)]
mod wait_tests {
    use super::*;
    use octocode_github::{ClientWait, ClientWaitKind};

    fn waited(waits: &[ClientWait]) -> Value {
        let mut data = json!({"files": []});
        disclose_client_waits(&mut data, waits);
        data
    }

    /// A wait a limit caused is a warning that names its cause and whole
    /// seconds (rounded up); routine spacing and no wait add nothing.
    #[test]
    fn a_limit_wait_is_a_warning_and_spacing_or_none_adds_nothing() {
        let quota = ClientWait {
            kind: ClientWaitKind::QuotaPacing,
            ms: 1_200,
        };
        let spacing = ClientWait {
            kind: ClientWaitKind::Spacing,
            ms: 9_000,
        };
        let data = waited(&[quota, spacing]);
        let warnings = data["warnings"].as_array().expect("one warning");
        assert_eq!(warnings.len(), 1, "{data}");
        let text = warnings[0].as_str().expect("text");
        assert!(text.starts_with("Waited 2s for "), "{text}");
        assert!(text.contains("quota"), "{text}");
        assert_eq!(waited(&[spacing]), json!({"files": []}));
        assert_eq!(waited(&[]), json!({"files": []}));
    }

    /// A retry waits for the client's own backoff as often as for a delay
    /// GitHub asked for, so its warning credits GitHub with no header.
    #[test]
    fn a_retry_wait_claims_no_header_github_may_not_have_sent() {
        let data = waited(&[ClientWait {
            kind: ClientWaitKind::Retry,
            ms: 300,
        }]);
        let text = data["warnings"][0].as_str().expect("one warning");
        assert!(text.starts_with("Waited 1s for "), "{text}");
        assert!(text.contains("retry"), "{text}");
        assert!(!text.contains("retry-after"), "{text}");
    }
}
