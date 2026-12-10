use super::{Outcome, Path, ToolMetadata, ToolStatus, ToolUpdate, Value, relativize};
pub(super) fn parse_tool_update(update: &Value, root: &Path) -> Option<ToolUpdate> {
    let id = update
        .get("toolCallId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let title = update
        .get("title")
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
            name: update["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            kind: update["kind"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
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
        diffs: super::tool_detail::diffs(update, root),
        workers: super::tool_detail::workers(update),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tool_identity_and_lifecycle_survive_sparse_streaming_updates() {
        let root = Path::new(".");
        let first = json!({"sessionUpdate":"tool_call", "toolCallId":"bash:1",
            "name":"bash", "kind":"execute", "title":"Run tests"});
        let mut call = parse_tool_update(&first, root).unwrap();
        assert_eq!(call.metadata.status, Some(ToolStatus::Pending));
        for (status, expected) in [
            ("in_progress", ToolStatus::Running),
            ("completed", ToolStatus::Completed),
        ] {
            let mut next =
                parse_tool_update(&json!({"toolCallId":"bash:1", "status":status}), root).unwrap();
            next.inherit(&call);
            assert_eq!(next.metadata.name.as_deref(), Some("bash"));
            assert_eq!(next.metadata.kind.as_deref(), Some("execute"));
            assert_eq!(next.metadata.status, Some(expected));
            call = next;
        }
        let mut tail = parse_tool_update(
            &json!({"toolCallId":"bash:1", "content":[
                {"type":"content", "content":{"type":"text", "text":"final output"}}
            ]}),
            root,
        )
        .unwrap();
        tail.inherit(&call);
        assert_eq!(tail.metadata.status, Some(ToolStatus::Completed));
        assert_eq!(tail.outcome, call.outcome);
        assert_eq!(tail.output.as_deref(), Some("final output"));
    }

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

    #[test]
    fn diff_content_and_swarm_rows_reach_the_tool_update_and_survive_sparse_updates() {
        let root = Path::new("/ws");
        let done = json!({"toolCallId":"e1","status":"completed","content":[
            {"type":"content","content":{"type":"text","text":"Edited a.rs. revision=r1"}},
            {"type":"diff","path":"/ws/src/a.rs","oldText":"v0\n","newText":"v1\n"},
            {"type":"diff","path":"/ws/new.rs","oldText":null,"newText":"n\n"}
        ]});
        let card = parse_tool_update(&done, root).unwrap();
        assert!(card.has_diff);
        assert_eq!(card.diffs.len(), 2);
        assert_eq!(card.diffs[0].path, "src/a.rs");
        assert_eq!(card.diffs[0].old_text.as_deref(), Some("v0\n"));
        assert_eq!(card.diffs[1].old_text, None);
        let swarm = json!({"toolCallId":"s1","status":"in_progress","_meta":{(crate::acp::SWARM_PROGRESS):{"workers":[
            {"id":"w1","role":"auditor","mode":"research","status":"running","model":"m","elapsedMs":1200,"rounds":2,"lastAction":"search src","inputTokens":900,"outputTokens":40,"cacheReadTokens":800,"cacheWriteTokens":0}
        ]}}});
        let rows = parse_tool_update(&swarm, root).unwrap();
        let worker = &rows.workers.as_ref().unwrap()[0];
        assert_eq!(
            (worker.id.as_str(), worker.status.as_str(), worker.rounds),
            ("w1", "running", 2)
        );
        assert_eq!(
            (worker.input_tokens, worker.cache_read_tokens),
            (Some(900), Some(800))
        );
        let mut sparse = parse_tool_update(&json!({"toolCallId":"s1"}), root).unwrap();
        sparse.inherit(&rows);
        assert_eq!(sparse.workers, rows.workers);
        let mut later = parse_tool_update(&json!({"toolCallId":"e1"}), root).unwrap();
        later.inherit(&card);
        assert_eq!(later.diffs, card.diffs);
    }

    #[test]
    fn a_journaled_swarm_card_rebuilds_every_worker_with_brief_trail_and_metrics() {
        let settled = json!({"toolCallId":"s1","status":"completed","_meta":{(crate::acp::SWARM_PROGRESS):{"workers":[{
            "id":"w1","role":"auditor","mode":"research","status":"stopped","model":"m",
            "startedAt":1_700_000_000_000_u64,"elapsedMs":4_200,"rounds":3,"toolCalls":5,
            "lastAction":"search path src","inputTokens":10,
            "trail":[{"tool":"search","summary":"path src","status":"completed","elapsedMs":12}],
            "brief":{"plan":"Look","goals":"Find","kpis":["one"],"references":["a.rs:1"]}
        }]}}});
        let card = parse_tool_update(&settled, Path::new("/ws")).unwrap();
        let worker = &card.workers.as_ref().unwrap()[0];
        assert_eq!(worker.status, "stopped");
        assert_eq!(
            (worker.tool_calls, worker.started_at),
            (5, Some(1_700_000_000_000))
        );
        assert_eq!(worker.trail[0].summary, "path src");
        assert_eq!(worker.trail[0].elapsed_ms, 12);
        let brief = worker.brief.as_ref().unwrap();
        assert_eq!(
            (brief.plan.as_str(), brief.kpis.as_slice()),
            ("Look", &["one".to_owned()][..])
        );
        assert_eq!(brief.references, ["a.rs:1"]);
    }
}
