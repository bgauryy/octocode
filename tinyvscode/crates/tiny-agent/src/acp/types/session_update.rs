//! `session/update` notifications mapped to [`AcpEvent`]s.
use std::path::Path;

use serde_json::Value;

use super::AcpEvent;
use super::tool::parse_tool_update;

pub(in crate::acp) fn parse_session_update(params: &Value, root: &Path) -> Option<AcpEvent> {
    let session_id = params
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let update = params.get("update")?;
    let kind = update.get("sessionUpdate").and_then(Value::as_str)?;
    match kind {
        "plan" => crate::acp::plan::parse(session_id, update),
        "config_option_update" => crate::acp::models::update(session_id.clone(), update, false)
            .or_else(|| crate::acp::models::mode_update(session_id.clone(), update, false))
            .or_else(|| crate::acp::models::cache_update(session_id, update, false)),
        "user_message_chunk" if update["content"]["type"] != "image" => {
            chunk_text(update).map(|text| AcpEvent::UserChunk { session_id, text })
        }
        "agent_message_chunk" | "user_message_chunk" if update["content"]["type"] == "image" => {
            Some(crate::acp::image::parse(session_id, &update["content"]))
        }
        "agent_message_chunk" => {
            chunk_text(update).map(|text| AcpEvent::AgentChunk { session_id, text })
        }
        crate::acp::CHECKPOINT_UPDATE => {
            let bytes: Option<(u64, u64)> = serde_json::from_value(update["bytes"].clone()).ok()?;
            bytes
                .is_none_or(|(before, after)| before > after)
                .then_some(AcpEvent::Checkpoint { session_id, bytes })
        }
        crate::acp::COMPACTION_UPDATE => match update["status"].as_str()? {
            "in_progress" => Some(AcpEvent::Compaction {
                session_id,
                active: true,
            }),
            "completed" | "failed" => Some(AcpEvent::Compaction {
                session_id,
                active: false,
            }),
            _ => None,
        },
        crate::usage::HISTORY_UPDATE => {
            crate::usage::TurnUsage::from_metadata(update).map(|report| AcpEvent::Usage {
                session_id,
                report: Box::new(report),
            })
        }
        "agent_thought_chunk" => {
            chunk_text(update).map(|text| AcpEvent::ThoughtChunk { session_id, text })
        }
        "tool_call" | "tool_call_update" => Some(AcpEvent::ToolCall {
            session_id,
            update: parse_tool_update(update, root)?,
        }),
        // Unknown `session/update` variants are ignored per the ACP specification.
        _ => None,
    }
}

fn chunk_text(update: &Value) -> Option<String> {
    let content = update.get("content")?;
    let text = if content.get("type").and_then(Value::as_str) == Some("text") {
        content.get("text")?.as_str()?
    } else {
        content.as_str()?
    };
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_text_content_is_displayed() {
        let text = |content: Value| chunk_text(&json!({"content": content}));
        assert_eq!(
            text(json!({"type":"text","text":"public"})).as_deref(),
            Some("public")
        );
        assert_eq!(text(json!("legacy")).as_deref(), Some("legacy"));
        assert!(text(json!({"type":"thinking","text":"private"})).is_none());
        assert!(text(json!({"text":"unknown"})).is_none());
    }

    #[test]
    fn compaction_status_maps_to_an_active_flag_and_unknown_statuses_are_ignored() {
        let frame = |status: &str| json!({"sessionId":"s1","update":{"sessionUpdate":"_tinyeditor/compaction","status":status,"reason":"overflow"}});
        let root = Path::new("/ws");
        for (status, active) in [
            ("in_progress", true),
            ("completed", false),
            ("failed", false),
        ] {
            assert_eq!(
                parse_session_update(&frame(status), root),
                Some(AcpEvent::Compaction {
                    session_id: "s1".into(),
                    active
                })
            );
        }
        assert_eq!(parse_session_update(&frame("later"), root), None);
    }
}
