//! Displayable raster attachments only. ACP raw image payloads never enter transcript text.
use super::AcpEvent;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;
pub(super) fn parse(session_id: String, content: &Value) -> AcpEvent {
    const LIMIT: usize = 8 << 20;
    let bytes = content["data"]
        .as_str()
        .filter(|data| data.len() <= LIMIT.div_ceil(3) * 4)
        .and_then(|s| match content["mimeType"].as_str()? {
            "image/png" | "image/jpeg" | "image/webp" | "image/gif" => STANDARD.decode(s).ok(),
            _ => None,
        })
        .filter(|b| b.len() <= LIMIT && !b.is_empty())
        .map(Into::into);
    AcpEvent::Image { session_id, bytes }
}
