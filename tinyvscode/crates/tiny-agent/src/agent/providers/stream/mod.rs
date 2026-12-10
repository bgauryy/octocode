//! Bounded SSE decoding. Only complete, validated native messages may request tools.
mod anthropic;
mod gemini;
pub(in crate::agent) use gemini::blocked_prompt as gemini_blocked_prompt;
mod openai;
mod responses;
#[cfg(test)]
mod responses_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod thinking_tests;
#[cfg(test)]
mod vendor_tests;

use super::Wire;
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::io::BufRead;

#[cfg(test)]
pub(in crate::agent) fn decode(
    reader: &mut (impl BufRead + ?Sized),
    wire: Wire,
    key: Option<&str>,
    emit: &mut dyn FnMut(String) -> Result<()>,
) -> Result<Value> {
    decode_with_thoughts(reader, wire, key, emit, &mut |_| Ok(()))
}

/// A provider's mid-stream error event, with its own message (bounded, credential redacted).
fn stream_error(error: &Value, secret: &str) -> String {
    let message: String = error["message"]
        .as_str()
        .or_else(|| error.as_str())
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(300)
        .collect();
    let message = if secret.is_empty() {
        message
    } else {
        message.replace(secret, "[redacted]")
    };
    if message.trim().is_empty() {
        "Provider stream failed".to_owned()
    } else {
        format!("Provider stream failed: {}", message.trim())
    }
}

pub(in crate::agent) fn decode_with_thoughts(
    reader: &mut (impl BufRead + ?Sized),
    wire: Wire,
    key: Option<&str>,
    emit: &mut dyn FnMut(String) -> Result<()>,
    emit_thought: &mut dyn FnMut(String) -> Result<()>,
) -> Result<Value> {
    let mut response = match wire {
        Wire::OpenAiChat => Response::OpenAi(openai::Chunks::default()),
        Wire::OpenAiResponses => Response::Responses(responses::Events::default()),
        Wire::AnthropicMessages { .. } => Response::Anthropic(anthropic::Blocks::default()),
        Wire::GeminiGenerateContent => Response::Gemini(gemini::Candidates::default()),
    };
    let secret = key.unwrap_or_default();
    let mut visible = Redaction::new(secret);
    let mut thoughts = Redaction::new(secret);
    let mut line = String::new();
    let mut data = String::new();
    let mut terminated = false;
    // Whether any text or reasoning reached the person: until then a failed stream can be
    // sent again without showing anything twice.
    let mut shown = false;
    loop {
        line.clear();
        let eof = reader
            .read_line(&mut line)
            .context("Could not read provider stream")?
            == 0;
        let field = line.trim_end_matches(['\r', '\n']);
        if field.is_empty() {
            if !data.is_empty() {
                ensure!(!terminated, "Unexpected data after stream terminator");
                let payload = data.trim_end_matches('\n');
                if payload == "[DONE]" {
                    ensure!(
                        matches!(response, Response::OpenAi(_)),
                        "Unexpected stream terminator"
                    );
                    terminated = true;
                } else {
                    let chunk: Value = serde_json::from_str(payload)
                        .map_err(|_| anyhow::anyhow!("Invalid provider stream event"))?;
                    let error = match &response {
                        Response::Responses(_) => responses::error(&chunk),
                        _ => chunk.get("error"),
                    };
                    if let Some(error) = error {
                        let message = stream_error(error, secret);
                        if let Some(status) = (!shown).then(|| retryable_status(error)).flatten() {
                            return Err(super::transport::HttpStatus {
                                status,
                                detail: Some(message),
                                ..Default::default()
                            }
                            .into());
                        }
                        bail!("{message}");
                    }
                    let (text, thought) = match &mut response {
                        Response::OpenAi(state) => state.push(&chunk)?,
                        Response::Responses(state) => state.push(&chunk)?,
                        Response::Anthropic(state) => state.push(&chunk)?,
                        Response::Gemini(state) => state.push(&chunk)?,
                    };
                    shown |= !text.is_empty() || !thought.is_empty();
                    visible.push(&text, emit)?;
                    thoughts.push(&thought, emit_thought)?;
                }
                data.clear();
            }
            if eof {
                break;
            }
        } else if let Some(value) = field.strip_prefix("data:") {
            data.push_str(value.strip_prefix(' ').unwrap_or(value));
            data.push('\n');
        }
    }
    let native = match response {
        Response::OpenAi(state) => state.finish()?,
        Response::Responses(state) => state.finish()?,
        Response::Anthropic(state) => state.finish()?,
        Response::Gemini(state) => state.finish()?,
    };
    wire.check_stop(&native)?;
    if visible.matched > 0 {
        emit(visible.key[..visible.matched].to_owned())?;
    }
    if let Some(notice) = wire.cut_notice(&native) {
        // The turn's final text ends with the same line ([`Wire::final_text`]).
        emit(notice)?;
    }
    if thoughts.matched > 0 {
        emit_thought(thoughts.key[..thoughts.matched].to_owned())?;
    }
    Ok(native)
}

enum Response {
    OpenAi(openai::Chunks),
    Responses(responses::Events),
    Anthropic(anthropic::Blocks),
    Gemini(gemini::Candidates),
}

// A partial credential match crosses event boundaries. The prefix table keeps matching
// linear even when a key consists of repeated characters and each delta is one byte.
struct Redaction<'a> {
    key: &'a str,
    prefix: Vec<usize>,
    matched: usize,
}
impl<'a> Redaction<'a> {
    fn new(key: &'a str) -> Self {
        let bytes = key.as_bytes();
        let mut prefix = vec![0; bytes.len()];
        let mut n = 0;
        for i in 1..bytes.len() {
            while n > 0 && bytes[n] != bytes[i] {
                n = prefix[n - 1];
            }
            if bytes[n] == bytes[i] {
                n += 1;
            }
            prefix[i] = n;
        }
        Self {
            key,
            prefix,
            matched: 0,
        }
    }
    fn push(&mut self, text: &str, emit: &mut dyn FnMut(String) -> Result<()>) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        if self.key.is_empty() {
            return emit(text.to_owned());
        }
        let key = self.key.as_bytes();
        let mut safe = Vec::with_capacity(text.len());
        for &b in text.as_bytes() {
            while self.matched > 0 && b != key[self.matched] {
                let next = self.prefix[self.matched - 1];
                safe.extend_from_slice(&key[..self.matched - next]);
                self.matched = next;
            }
            if b == key[self.matched] {
                self.matched += 1;
                if self.matched == key.len() {
                    safe.extend_from_slice(b"[redacted]");
                    self.matched = 0;
                }
            } else {
                safe.push(b);
            }
        }
        if !safe.is_empty() {
            emit(String::from_utf8(safe).context("Invalid public text")?)?;
        }
        Ok(())
    }
}

/// The HTTP status a mid-stream error stands for, when it is one worth retrying: an
/// overloaded or failing server (Anthropic `overloaded_error` / `api_error`, `OpenAI`
/// `server_error`, Gemini `503`/`500`) or a rate limit. `OpenAI` Responses names it in `code`.
fn retryable_status(error: &Value) -> Option<u16> {
    let kind = error["type"].as_str().unwrap_or_default();
    let code = error["code"].as_str().unwrap_or_default();
    let named = |names: &[&str]| names.contains(&kind) || names.contains(&code);
    match error["code"].as_u64() {
        _ if named(&["overloaded_error"]) => Some(529),
        Some(429) => Some(429),
        _ if named(&["rate_limit_error", "rate_limit_exceeded"]) => Some(429),
        Some(500) => Some(500),
        _ if named(&["api_error", "server_error"]) => Some(500),
        Some(503) => Some(503),
        _ => None,
    }
}

fn index(chunk: &Value) -> Result<usize> {
    usize::try_from(
        chunk["index"]
            .as_u64()
            .context("Missing streamed block index")?,
    )
    .context("Invalid streamed block index")
}

fn field<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key].as_str().context("Invalid provider stream field")
}

fn merge_usage(target: &mut Value, part: &Value) {
    if let Some(map) = part.as_object() {
        for (k, v) in map {
            target[k] = v.clone();
        }
    }
}
