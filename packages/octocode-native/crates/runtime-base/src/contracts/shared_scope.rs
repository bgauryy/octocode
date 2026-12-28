//! A file batch has one source per row, whether callers spell it once
//! or once per file. Expand before normalization, validation and cache keys.
//! Check every row before mutating any, so a conflicting source never runs.
use crate::id::ToolId;
use serde_json::Value;

use super::issue::ValidationIssue;

pub(super) fn expand(tool: ToolId, input: &mut Value) -> Result<(), Box<ValidationIssue>> {
    if tool != ToolId::GhGetFileContent || input.get("cursor").is_some() {
        return Ok(());
    }
    let Some(rows) = input.get("queries").and_then(Value::as_array) else {
        return Ok(());
    };
    // A lone field beside a single row still goes through misplaced-field
    // repair. A shared scope always supplies the pair.
    if input.get("owner").is_none() || input.get("repo").is_none() {
        return Ok(());
    }
    if rows.is_empty() || super::batch_limit(tool).is_some_and(|limit| rows.len() > limit) {
        return Ok(());
    }
    let keys = if input.get("ref").is_some() {
        &["owner", "repo", "ref"][..]
    } else {
        &["owner", "repo"][..]
    };
    let invalid = |path, message| {
        Box::new(ValidationIssue {
            rule_id: "envelope.scope".into(),
            path,
            message,
            schema: None,
            received: None,
        })
    };
    for &key in keys {
        if input[key].as_str().is_none_or(|s| s.trim().is_empty()) {
            return Err(invalid(
                vec![key.to_owned()],
                format!("Shared {key} must be a nonempty string."),
            ));
        }
        if let Some(index) = rows.iter().position(|row| row.get(key).is_some()) {
            return Err(invalid(
                vec!["queries".to_owned(), index.to_string(), key.to_owned()],
                format!(
                    "Remove {key} from the row to use the shared value, or put the repository and revision on each row."
                ),
            ));
        }
    }
    if let Some(fields) = input.as_object_mut() {
        for &key in keys {
            if let Some(value) = fields.shift_remove(key)
                && let Some(rows) = fields.get_mut("queries").and_then(Value::as_array_mut)
            {
                for row in rows.iter_mut().filter_map(Value::as_object_mut) {
                    row.insert(key.into(), value.clone());
                }
            }
        }
    }
    Ok(())
}
