//! Multimodal content blocks (`text`, `image`, `document` PDF, `audio`, `resource`, `resource_link`)
//! across ACP `session/prompt`, journal persistence, tool outputs, and `OpenAI` / Anthropic / Gemini wires.

use std::fmt::Write as _;

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Message, Wire, envelope};

pub const MAX_MEDIA_BYTES: usize = 8 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MediaPart {
    Image {
        mime_type: String,
        data: String,
    },
    Document {
        mime_type: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        data: String,
    },
    Audio {
        mime_type: String,
        data: String,
    },
}

impl MediaPart {
    #[must_use]
    pub fn context_bytes(&self) -> usize {
        match self {
            Self::Image { data, .. } | Self::Audio { data, .. } => data.len(),
            Self::Document { data, name, .. } => data.len() + name.as_ref().map_or(0, String::len),
        }
    }
}

fn validate_base64(raw: &str, label: &str) -> Result<(String, usize)> {
    let trimmed = raw.trim();
    ensure!(
        !trimmed.is_empty() && trimmed.len() <= MAX_MEDIA_BYTES.div_ceil(3) * 4,
        "{label} exceeds 8 MiB attachment limit"
    );
    let decoded = STANDARD
        .decode(trimmed)
        .with_context(|| format!("Invalid base64 payload in {label}"))?;
    ensure!(
        !decoded.is_empty() && decoded.len() <= MAX_MEDIA_BYTES,
        "{label} decoded size must be 1..={MAX_MEDIA_BYTES} bytes"
    );
    Ok((trimmed.to_owned(), decoded.len()))
}

fn normalize_image_mime(raw: &str) -> Result<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "image/png" => Ok("image/png"),
        "image/jpeg" | "image/jpg" => Ok("image/jpeg"),
        "image/webp" => Ok("image/webp"),
        "image/gif" => Ok("image/gif"),
        other => bail!("Unsupported image mimeType `{other}`; expected png, jpeg, webp, or gif"),
    }
}

fn normalize_audio_mime(raw: &str) -> Result<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "audio/wav" | "audio/x-wav" => Ok("audio/wav"),
        "audio/mp3" | "audio/mpeg" => Ok("audio/mp3"),
        other => bail!("Unsupported audio mimeType `{other}`; expected audio/wav or audio/mp3"),
    }
}

fn parse_data_uri(uri: &str) -> Option<(&str, &str)> {
    let rest = uri.trim().strip_prefix("data:")?;
    rest.split_once(";base64,")
}

/// Parses ACP `session/prompt` blocks (`text`, `image`, `document`, `audio`, `resource`, `resource_link`).
pub(in crate::agent) fn parse_prompt_blocks(
    blocks: &[Value],
    secret: Option<&str>,
) -> Result<Message> {
    ensure!(!blocks.is_empty(), "Empty prompt");
    let mut text = String::new();
    let mut parts = Vec::new();
    for block in blocks {
        parse_one_block(block, &mut text, &mut parts)?;
    }
    if let Some(key) = secret.filter(|k| !k.is_empty()) {
        ensure!(
            !text.contains(key)
                && parts.iter().all(|p| match p {
                    MediaPart::Document { name: Some(n), .. } => !n.contains(key),
                    _ => true,
                }),
            "The prompt contains the provider credential"
        );
    }
    if parts.is_empty() {
        ensure!(!text.trim().is_empty(), "Empty prompt");
        Ok(Message::User(text))
    } else {
        let caption = if text.trim().is_empty() {
            "[Attachment]".to_owned()
        } else {
            text
        };
        Ok(Message::UserMedia {
            text: caption,
            parts: parts.into(),
        })
    }
}

fn parse_one_block(block: &Value, text: &mut String, parts: &mut Vec<MediaPart>) -> Result<()> {
    let kind = block["type"]
        .as_str()
        .context("Prompt block missing `type`")?;
    match kind {
        "text" => text.push_str(block["text"].as_str().context("Missing `text`")?),
        "image" | "image_url" => {
            let (mime, b64) = if let Some(url) = block
                .pointer("/image_url/url")
                .or_else(|| block.get("url"))
                .and_then(Value::as_str)
            {
                parse_data_uri(url).context("`image_url` requires `data:<mime>;base64,...`")?
            } else if let Some(src) = block.get("source") {
                (
                    src["media_type"].as_str().context("Missing `media_type`")?,
                    src["data"].as_str().context("Missing image `data`")?,
                )
            } else {
                (
                    block["mimeType"]
                        .as_str()
                        .context("Missing image `mimeType`")?,
                    block["data"].as_str().context("Missing image `data`")?,
                )
            };
            let norm = normalize_image_mime(mime)?;
            let (clean, _) = validate_base64(b64, "image block")?;
            parts.push(MediaPart::Image {
                mime_type: norm.to_owned(),
                data: clean,
            });
        }
        "document" => {
            let mime = block["mimeType"]
                .as_str()
                .or_else(|| block.pointer("/source/media_type").and_then(Value::as_str))
                .unwrap_or("application/pdf");
            ensure!(
                mime.eq_ignore_ascii_case("application/pdf"),
                "Unsupported document `{mime}`"
            );
            let raw = block["data"]
                .as_str()
                .or_else(|| block.pointer("/source/data").and_then(Value::as_str))
                .context("Missing document `data`")?;
            let (clean, _) = validate_base64(raw, "document block")?;
            parts.push(MediaPart::Document {
                mime_type: "application/pdf".to_owned(),
                name: block["name"].as_str().map(str::to_owned),
                data: clean,
            });
        }
        "audio" => {
            let norm =
                normalize_audio_mime(block["mimeType"].as_str().context("Missing `mimeType`")?)?;
            let (clean, _) =
                validate_base64(block["data"].as_str().context("Missing `data`")?, "audio")?;
            parts.push(MediaPart::Audio {
                mime_type: norm.to_owned(),
                data: clean,
            });
        }
        "resource" => parse_resource_block(block, text, parts)?,
        "resource_link" => {
            let uri = block["uri"].as_str().context("Missing `uri`")?;
            let name = block["name"].as_str().unwrap_or(uri);
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            let _ = write!(text, "[Resource link: {name} ({uri})]");
        }
        other => bail!("Unsupported prompt block type `{other}`"),
    }
    Ok(())
}

fn parse_resource_block(
    block: &Value,
    text: &mut String,
    parts: &mut Vec<MediaPart>,
) -> Result<()> {
    let res = block.get("resource").context("Missing `resource` object")?;
    let uri = res["uri"].as_str().unwrap_or("embedded");
    if let Some(res_text) = res["text"].as_str() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&envelope::wrap_untrusted_context(
            &format!("resource:{uri}"),
            "Attached resource:",
            res_text,
        ));
    } else if let Some(blob) = res["blob"].as_str() {
        let mime = res["mimeType"]
            .as_str()
            .unwrap_or("application/octet-stream");
        if mime.eq_ignore_ascii_case("application/pdf") {
            let (clean, _) = validate_base64(blob, "resource PDF")?;
            parts.push(MediaPart::Document {
                mime_type: "application/pdf".to_owned(),
                name: Some(uri.to_owned()),
                data: clean,
            });
        } else {
            let norm = normalize_image_mime(mime)?;
            let (clean, _) = validate_base64(blob, "resource image")?;
            parts.push(MediaPart::Image {
                mime_type: norm.to_owned(),
                data: clean,
            });
        }
    } else {
        bail!("`resource` block requires `text` or `blob`");
    }
    Ok(())
}

/// Refuses an attached image the provider cannot read, naming the formats it can. xAI reads
/// JPEG, PNG and WebP only (<https://docs.x.ai/docs/guides/image-understanding>).
pub(in crate::agent) fn check_provider_images(base_url: &str, message: &Message) -> Result<()> {
    let Message::UserMedia { parts, .. } = message else {
        return Ok(());
    };
    if !crate::agent::providers::discover::is_xai(base_url) {
        return Ok(());
    }
    for part in parts.iter() {
        if let MediaPart::Image { mime_type, .. } = part {
            ensure!(
                matches!(
                    mime_type.as_str(),
                    "image/jpeg" | "image/png" | "image/webp"
                ),
                "xAI reads JPEG, PNG and WebP images; this attachment is {mime_type}. Convert it \
                 to one of those formats and attach it again."
            );
        }
    }
    Ok(())
}

/// Encodes a multimodal user message into native `OpenAI` (Chat or Responses), Anthropic, or
/// Gemini wire format.
#[must_use]
pub(in crate::agent) fn encode_user_media(wire: Wire, text: &str, parts: &[MediaPart]) -> Value {
    match wire {
        Wire::OpenAiChat => {
            let mut arr = vec![json!({ "type": "text", "text": text })];
            for part in parts {
                match part {
                    MediaPart::Image { mime_type, data } => {
                        arr.push(json!({
                            "type": "image_url",
                            "image_url": { "url": format!("data:{mime_type};base64,{data}") }
                        }));
                    }
                    MediaPart::Document {
                        mime_type,
                        name,
                        data,
                    } => {
                        arr.push(json!({
                            "type": "file",
                            "file": {
                                "filename": name.as_deref().unwrap_or("document.pdf"),
                                "file_data": format!("data:{mime_type};base64,{data}")
                            }
                        }));
                    }
                    MediaPart::Audio { mime_type, data } => {
                        let fmt = if mime_type.contains("mp3") {
                            "mp3"
                        } else {
                            "wav"
                        };
                        arr.push(json!({
                            "type": "input_audio",
                            "input_audio": { "data": data, "format": fmt }
                        }));
                    }
                }
            }
            json!({ "role": "user", "content": arr })
        }
        Wire::OpenAiResponses => crate::agent::providers::responses::user_media(text, parts),
        Wire::AnthropicMessages { .. } => {
            let mut arr = Vec::with_capacity(parts.len() + 1);
            let mut notes = String::new();
            for part in parts {
                match part {
                    MediaPart::Image { mime_type, data } => {
                        arr.push(json!({
                            "type": "image",
                            "source": { "type": "base64", "media_type": mime_type, "data": data }
                        }));
                    }
                    MediaPart::Document {
                        mime_type, data, ..
                    } => {
                        arr.push(json!({
                            "type": "document",
                            "source": { "type": "base64", "media_type": mime_type, "data": data }
                        }));
                    }
                    MediaPart::Audio { mime_type, .. } => {
                        let _ = write!(
                            notes,
                            "\n[Attached audio ({mime_type}) omitted: unsupported on Anthropic Messages wire]"
                        );
                    }
                }
            }
            arr.push(json!({ "type": "text", "text": format!("{text}{notes}") }));
            json!({ "role": "user", "content": arr })
        }
        Wire::GeminiGenerateContent => {
            let mut arr = Vec::with_capacity(parts.len() + 1);
            for part in parts {
                let (mime, data) = match part {
                    MediaPart::Image { mime_type, data }
                    | MediaPart::Document {
                        mime_type, data, ..
                    }
                    | MediaPart::Audio { mime_type, data } => (mime_type, data),
                };
                arr.push(json!({ "inlineData": { "mimeType": mime, "data": data } }));
            }
            arr.push(json!({ "text": text }));
            json!({ "role": "user", "parts": arr })
        }
    }
}

/// Extracts valid MCP image blocks (`type: "image"`) from `result["content"]` so providers receive
/// native Vision blocks instead of hundred-kilobyte base64 JSON strings.
pub(in crate::agent) fn extract_tool_images(result: &mut Value) -> Vec<(String, String)> {
    let Some(items) = result.get_mut("content").and_then(Value::as_array_mut) else {
        return Vec::new();
    };
    let mut images = Vec::new();
    for item in items {
        if item["type"] != "image" {
            continue;
        }
        let Some(raw_mime) = item["mimeType"].as_str() else {
            continue;
        };
        let Some(raw_data) = item["data"].as_str() else {
            continue;
        };
        let Ok(norm_mime) = normalize_image_mime(raw_mime) else {
            continue;
        };
        let Ok((clean_b64, byte_len)) = validate_base64(raw_data, "tool image") else {
            continue;
        };
        *item = json!({
            "type": "text",
            "text": format!("[Tool image attached ({norm_mime}, {byte_len} bytes)]")
        });
        images.push((norm_mime.to_owned(), clean_b64));
    }
    images
}

#[cfg(test)]
#[path = "multimodal_tests.rs"]
mod tests;
