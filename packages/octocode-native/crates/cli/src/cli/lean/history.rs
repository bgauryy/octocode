//! Lossless changes to history rows after redaction and page selection.
mod workflows;
use super::columns;
use serde_json::{Map, Value};

/// A local numeric issue or PR id followed by facts needs no absent
/// date/author slots. Only touch the head, never placeholder text in titles.
/// Keep a single absent slot, which disambiguates the remaining one.
pub(super) fn project(data: &mut Map<String, Value>) {
    columns::project(data, "alerts");
    shared_target(data);
    title_lists(data);
    for key in ["pullRequests", "issues"] {
        let Some(rows) = data.get_mut(key).and_then(Value::as_array_mut) else {
            continue;
        };
        for row in rows {
            if let Value::String(line) = row
                && let Some((id, rest)) = line.split_once(' ')
                && rest.starts_with("- - ")
                && !id.is_empty()
                && id.bytes().all(|byte| byte.is_ascii_digit())
            {
                let start = id.len();
                line.drain(start..start + 4);
            }
        }
    }
}

pub(super) fn title_lists(data: &mut Map<String, Value>) {
    workflows::project(data);
    titles(data, "pullRequests", "prTitles");
    titles(data, "issues", "issueTitles");
}

/// A title-only projection still carries the item number. Never replace
/// placeholder-looking text inside the title itself.
fn titles(data: &mut Map<String, Value>, list: &str, titles: &str) {
    if data.contains_key(titles) {
        return;
    }
    let Some(items) = data.get_mut(list).and_then(Value::as_array_mut) else {
        return;
    };
    if items.is_empty()
        || list.len() + items.len() * 4 <= titles.len()
        || !items.iter().all(|x| {
            x.as_str()
                .and_then(|s| s.split_once(" - -: "))
                .is_some_and(|(id, _)| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        })
    {
        return;
    }
    for item in items {
        if let Value::String(s) = item
            && let Some(i) = s.find(" - -: ")
        {
            s.drain(i..i + 4);
        }
    }
    if let Some(items) = data.shift_remove(list) {
        data.insert(titles.into(), items);
    }
}

/// The line writer places base= only after all three head slots.
/// No token it accepts contains whitespace or ends with a colon.
/// Treat everything after the first separator as opaque title bytes.
fn target(line: &str) -> Option<(&str, usize)> {
    let head = line.split_once(": ").map_or(line, |(head, _)| head);
    if head
        .split(' ')
        .any(|part| part.is_empty() || part.ends_with(':') || part.contains(char::is_whitespace))
    {
        return None;
    }
    let mut words = head.split(' ');
    if !words.next()?.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    words.next()?;
    words.next()?;
    let mut branches = words.filter_map(|part| part.strip_prefix("base="));
    let branch = branches.next()?;
    if branch.is_empty() || branches.next().is_some() {
        return None;
    }
    let position = head.rfind(" base=")?;
    Some((branch, position))
}

/// Hoist only an identical explicit target from every PR, after sanitizing.
/// The page's single key and quotes must cost less than all removed tokens.
fn shared_target(data: &mut Map<String, Value>) {
    if data.contains_key("baseRef") {
        return;
    }
    let Some(rows) = data.get_mut("pullRequests").and_then(Value::as_array_mut) else {
        return;
    };
    if rows.len() < 2 {
        return;
    }
    let Some((branch, _)) = rows.first().and_then(Value::as_str).and_then(target) else {
        return;
    };
    let width = " base=".len() + branch.len();
    if width * rows.len() <= r#","baseRef":"""#.len() + branch.len()
        || rows
            .iter()
            .skip(1)
            .any(|row| row.as_str().and_then(target).map(|(b, _)| b) != Some(branch))
    {
        return;
    }
    let branch = branch.to_owned();
    for row in rows {
        if let Value::String(line) = row
            && let Some((_, at)) = target(line)
        {
            line.drain(at..at + width);
        }
    }
    data.insert("baseRef".into(), Value::String(branch));
}

#[cfg(test)]
mod tests;
