//! Client-facing `session/update` frames: live emission and journal replay.
use super::Message;
use crate::rpc;
use anyhow::Result;
use serde_json::{Value, json};
use std::io;

pub(super) fn emit(value: &Value) -> Result<()> {
    Ok(rpc::write_message(&mut io::stdout().lock(), value)?)
}

pub(super) fn public_update(event: &Value) -> bool {
    matches!(
        event["sessionUpdate"].as_str(),
        Some(
            "agent_message_chunk"
                | "agent_thought_chunk"
                | "tool_call"
                | "tool_call_update"
                | crate::usage::HISTORY_UPDATE
        )
    )
}

pub(super) fn chunk(id: &str, message: &Message) -> Result<()> {
    if let Message::Checkpoint { bytes, .. } = message {
        return emit(
            &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":id,"update":{
                "sessionUpdate":crate::acp::CHECKPOINT_UPDATE,"bytes":bytes
            }}}),
        );
    }
    if let Message::ToolExchange { display, .. } = message {
        for update in display.iter().filter(|event| public_update(event)) {
            emit_update(id, update)?;
        }
        return Ok(());
    }
    if let Message::UserMedia { text, parts } = message {
        for part in parts.iter() {
            if let crate::direct::context::multimodal::MediaPart::Image { mime_type, data } = part {
                emit(
                    &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":id,"update":{"sessionUpdate":"user_message_chunk","content":{"type":"image","mimeType":mime_type,"data":data}}}}),
                )?;
            }
        }
        return emit(
            &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":id,"update":{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":text}}}}),
        );
    }
    let (role, text) = message.parts();
    let kind = if role == "user" {
        "user_message_chunk"
    } else {
        "agent_message_chunk"
    };
    emit(
        &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":id,"update":{"sessionUpdate":kind,"content":{"type":"text","text":text}}}}),
    )
}

pub(super) fn emit_update(id: &str, update: &Value) -> Result<()> {
    emit(
        &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":id,"update":update}}),
    )
}
