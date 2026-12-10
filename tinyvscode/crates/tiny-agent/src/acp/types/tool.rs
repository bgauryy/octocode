use super::{Outcome, Path, ToolMetadata, ToolStatus, ToolUpdate, Value, relativize};
pub(super) fn parse_tool_update(update: &Value, root: &Path) -> Option<ToolUpdate> {
    let id = update
        .get("toolCallId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let title = update
        .get("title")
        .or_else(|| update.get("kind"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or_default()
        .to_owned();
    let status = update
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("in_progress");
    let outcome = match status {
        "completed" => Outcome::Ok(String::new()),
        "failed" => Outcome::Error(
            update
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("failed")
                .to_owned(),
        ),
        _ => Outcome::Running,
    };
    let mut locations = Vec::new();
    if let Some(items) = update.get("locations").and_then(Value::as_array) {
        for loc in items {
            if let Some(raw_path) = loc.get("path").and_then(Value::as_str) {
                let rel = relativize(raw_path, root);
                let line = loc
                    .get("line")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok());
                locations.push((rel, line));
            }
        }
    }
    let mut has_diff = false;
    if let Some(content) = update.get("content").and_then(Value::as_array) {
        for block in content {
            if block.get("type").and_then(Value::as_str) == Some("diff") {
                has_diff = true;
                if locations.is_empty()
                    && let Some(raw_path) = block.get("path").and_then(Value::as_str)
                {
                    locations.push((relativize(raw_path, root), None));
                }
            }
        }
    }
    // ACP content blocks are displayable. rawInput, rawOutput and non-text payloads are opaque.
    let output = update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "content" && block["content"]["type"] == "text")
        .filter_map(|block| block["content"]["text"].as_str())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Some(ToolUpdate {
        metadata: ToolMetadata {
            name: update["name"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
            kind: update["kind"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
            status: match update["status"].as_str() {
                Some("pending") => Some(ToolStatus::Pending),
                Some("in_progress") => Some(ToolStatus::Running),
                Some("completed") => Some(ToolStatus::Completed),
                Some("failed") => Some(ToolStatus::Failed),
                _ if update["sessionUpdate"] == "tool_call" => Some(ToolStatus::Pending),
                _ => None,
            },
        },
        id,
        title,
        outcome,
        locations,
        has_diff,
        request: update["_meta"][crate::acp::PUBLIC_TOOL_REQUEST]
            .as_str()
            .filter(|text| !text.is_empty())
            .map(Into::into),
        output: (!output.is_empty()).then(|| output.into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sparse_completion_keeps_explicit_public_values_and_never_imports_raw_arguments() {
        let start = json!({"toolCallId":"1","title":"Read","rawInput":{"key":"secret"},"rawOutput":"secret","_meta":{(crate::acp::PUBLIC_TOOL_REQUEST):"line 3"}});
        let mut end = json!({"toolCallId":"1","status":"failed","error":"denied","rawInput":{"key":"secret"},"rawOutput":"secret","content":[{"type":"content","content":{"type":"text","text":"public output"}},{"type":"content","content":{"type":"thinking","text":"private"}}]});
        let root = Path::new(".");
        let first = parse_tool_update(&start, root).unwrap();
        let mut last = parse_tool_update(&end, root).unwrap();
        assert_eq!(last.request, None);
        last.inherit(&first);
        assert_eq!(last.request.as_deref(), Some("line 3"));
        assert_eq!(last.output.as_deref(), Some("public output"));
        assert_eq!(last.title, "Read");
        assert!(matches!(last.outcome, Outcome::Error(_)));
        end.as_object_mut().unwrap().remove("content");
        assert_eq!(parse_tool_update(&end, root).unwrap().output, None);
    }
    #[test]
    fn late_tool_detail_keeps_the_confirmed_outcome() {
        let root = Path::new(".");
        let details = json!({
            "toolCallId":"1",
            "content":[{"type":"content","content":{"type":"text","text":"late result"}}],
        });
        for status in ["completed", "failed"] {
            let initial = json!({"toolCallId":"1","title":"Read","status":status});
            let initial = parse_tool_update(&initial, root).unwrap();
            let mut details = parse_tool_update(&details, root).unwrap();
            details.inherit(&initial);
            assert_eq!(details.outcome, initial.outcome);
            assert_eq!(details.output.as_deref(), Some("late result"));
            assert_eq!(details.title, "Read");
        }
    }
}
