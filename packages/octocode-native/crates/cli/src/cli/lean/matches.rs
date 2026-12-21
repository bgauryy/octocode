//! Group identical single-line hit bodies within one file. Each page owns
//! its groups. A stable sort of the expanded occurrences by line restores
//! the original order, including ties and duplicate hits.
use octocode_runtime_base::response::numbered::{Mark, numbered_row};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

#[cfg(test)]
mod tests;

pub(super) fn project(data: &mut Map<String, Value>) {
    let Some(files) = data.get_mut("files").and_then(Value::as_array_mut) else {
        return;
    };
    for file in files.iter_mut().filter_map(Value::as_object_mut) {
        if file.get("path").is_some_and(Value::is_string)
            && !file.contains_key("matchGroups")
            && let Some(rows) = file.get("matches").and_then(Value::as_array)
            && let Some(groups) = grouped(rows)
        {
            file.shift_remove("matches");
            file.insert("matchGroups".into(), groups);
        }
    }
}

fn grouped(rows: &[Value]) -> Option<Value> {
    if rows.len() < 2 {
        return None;
    }
    let mut indices = HashMap::new();
    let mut occurrences = Vec::new();
    let mut repeated = 0;
    let mut previous = (0, 0);
    for row in rows {
        let hit = numbered_row(row.as_str()?)?;
        if hit.mark != Mark::Selected || hit.text.contains(['\r', '\n']) {
            return None;
        }
        // Grouped lines become JSON numbers, including in JS clients.
        let line = u32::try_from(hit.line).ok()?;
        let next = indices.len();
        let index = *indices.entry(hit.text).or_insert(next);
        if (line, index) < previous {
            return None;
        }
        previous = (line, index);
        if index != next {
            repeated += hit.text.len();
        }
        occurrences.push((index, line, hit.text));
    }
    // The digits cost the same. Require repeated raw text alone to pay for
    // the longer key, each wrapper and its comma, ignoring escaping savings.
    let overhead =
        "matchGroups".len() - "matches".len() + indices.len() * r#"{"text":"","lines":[]},"#.len();
    if repeated <= overhead {
        return None;
    }
    // Allocate per-group line lists only after proving the saving.
    let mut groups = Vec::with_capacity(indices.len());
    for (index, line, text) in occurrences {
        if index == groups.len() {
            groups.push((text, Vec::new()));
        }
        groups[index].1.push(line);
    }
    Some(
        groups
            .into_iter()
            .map(|(text, lines)| json!({"text":text,"lines":lines}))
            .collect(),
    )
}
