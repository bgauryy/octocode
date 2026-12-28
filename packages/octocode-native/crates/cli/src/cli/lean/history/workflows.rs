//! The workflow writer puts event first and workflow last among facts.
//! Titles are opaque, even when they look like more header tokens.
use serde_json::{Map, Value};
use std::ops::Range;

struct Header<'a> {
    event: Option<(&'a str, Range<usize>)>,
    workflow: Option<(&'a str, Range<usize>)>,
}

fn header(line: &str) -> Option<Header<'_>> {
    let head = line.split_once(": ").map_or(line, |(head, _)| head);
    let mut words = head.split(' ');
    let id = words.next()?;
    if !id.bytes().all(|b| b.is_ascii_digit()) || id.parse::<u64>().ok()? == 0 {
        return None;
    }
    let mut offset = id.len();
    let mut event = None;
    let mut workflow = None;
    for (i, word) in words.enumerate() {
        let end = offset + 1 + word.len();
        if word.is_empty()
            || word.ends_with(':')
            || word.contains(char::is_whitespace)
            || word.starts_with("workflowName=")
        {
            return None;
        }
        if let Some(value) = word.strip_prefix("event=") {
            if i != 3 || value.is_empty() {
                return None;
            }
            event = Some((value, offset..end));
        }
        if let Some(path) = word.strip_prefix("workflow=") {
            if i < 3 || end != head.len() || path.is_empty() {
                return None;
            }
            workflow = Some((path, offset + 1..end));
        }
        offset = end;
    }
    Some(Header { event, workflow })
}

fn short_name<'a>(names: &'a Map<String, Value>, path: &str) -> Option<&'a str> {
    let name = names.get(path)?.as_str()?;
    // A simple token costs its raw length in JSON. "Name" adds four bytes.
    (name.len() + "Name".len() < path.len()
        && !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !names
            .iter()
            .any(|(key, value)| key != path && value == name))
    .then_some(name)
}

pub(super) fn project(data: &mut Map<String, Value>) {
    let Some(rows) = data.get("workflowRuns").and_then(Value::as_array) else {
        return;
    };
    let names = data.get("workflows").and_then(Value::as_object);
    let mut changes = Vec::with_capacity(rows.len());
    let mut common = None;
    for (i, row) in rows.iter().enumerate() {
        let Some(Header { event, workflow }) = row.as_str().and_then(header) else {
            return;
        };
        let value = event.as_ref().map(|(value, _)| *value);
        if i == 0 {
            common = value;
        } else if common != value {
            common = None;
        }
        let replacement = workflow.and_then(|(path, range)| {
            let name = short_name(names?, path)?;
            Some((range, format!("workflowName={name}")))
        });
        changes.push((event.map(|(_, range)| range), replacement));
    }
    let event = common
        .filter(|value| {
            !data.contains_key("event")
                && rows.len() * (" event=".len() + value.len())
                    > r#","event":"""#.len() + value.len()
        })
        .map(str::to_owned);
    let Some(rows) = data.get_mut("workflowRuns").and_then(Value::as_array_mut) else {
        return;
    };
    for (row, (range, replacement)) in rows.iter_mut().zip(changes) {
        let Value::String(line) = row else { continue };
        if let Some((at, token)) = replacement {
            line.replace_range(at, &token);
        }
        if event.is_some()
            && let Some(at) = range
        {
            line.drain(at);
        }
    }
    if let Some(event) = event {
        data.insert("event".into(), Value::String(event));
    }
}
