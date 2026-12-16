//! A repository named in one value (`"owner/name"`, or its github.com URL)
//! where a row takes `owner` and `repo`: those two fields.
use super::Note;
use crate::contracts::{query_declares, validate::named_repository};
use crate::id::ToolId;
use serde_json::{Value, json};

/// Each row of a tool that takes `owner` and `repo`, and names both in one of
/// them, with the two in their own fields. A row whose other field names
/// another owner or repository stays as sent, for validation to refuse.
pub(super) fn read_named(id: ToolId, request: &mut Value, quiet: &mut Vec<Note>) {
    if !(query_declares(id, "owner") && query_declares(id, "repo")) {
        return;
    }
    let rows = request.get_mut("queries").and_then(Value::as_array_mut);
    for (index, row) in rows.into_iter().flatten().enumerate() {
        let Some(fields) = row.as_object_mut() else {
            continue;
        };
        let Some((owner, repo)) = named_repository(fields) else {
            continue;
        };
        let pair = format!("{owner}/{repo}");
        let agrees = |field: &str, name: &str| {
            fields.get(field).is_none_or(|sent| {
                sent.as_str().is_some_and(|sent| {
                    sent.eq_ignore_ascii_case(name)
                        || sent.contains('/') && sent.ends_with(pair.as_str())
                        || sent.contains("://")
                })
            })
        };
        if !(agrees("owner", &owner) && agrees("repo", &repo)) {
            continue;
        }
        quiet.push((Some(index), format!("{pair} as owner and repo")));
        fields.insert("owner".to_owned(), json!(owner));
        fields.insert("repo".to_owned(), json!(repo));
    }
}
