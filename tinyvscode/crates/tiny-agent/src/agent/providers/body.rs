//! A request body in each wire's own shape, and the visible text of each wire's reply.
use anyhow::{Result, ensure};
use serde_json::{Value, json};

use super::{Message, Wire, instructions, responses};
use crate::agent::{compact, context, transport};

impl Wire {
    pub(in crate::agent) fn body(self, model: &str, messages: &[Message]) -> Value {
        self.body_with_instructions(model, messages, instructions::AGENT)
    }

    /// The dialect a journal records, so a chat moved to another dialect replays its tool
    /// rounds as text ([`crate::agent::history`]).
    pub(in crate::agent) const fn tag(self) -> &'static str {
        match self {
            Self::OpenAiChat => "openai-chat",
            Self::OpenAiResponses => "openai-responses",
            Self::AnthropicMessages { .. } => "anthropic-messages",
            Self::GeminiGenerateContent => "gemini-generate-content",
        }
    }

    /// One plain text row (`user` or `assistant`) in this wire's shape.
    pub(in crate::agent) fn text_row(self, role: &str, text: &str) -> Value {
        if matches!(self, Self::GeminiGenerateContent) {
            let role = if role == "assistant" { "model" } else { role };
            json!({"role":role,"parts":[{"text":text}]})
        } else {
            json!({"role":role,"content":text})
        }
    }

    /// Whether this is one of `OpenAI`'s dialects: a `Bearer` key and `prompt_cache_key`.
    pub(in crate::agent) const fn is_openai(self) -> bool {
        matches!(self, Self::OpenAiChat | Self::OpenAiResponses)
    }

    /// How many rows the instructions take at the head of the conversation: `OpenAI`'s first
    /// message; the other wires carry them beside the rows.
    pub(in crate::agent) fn instruction_rows(self) -> usize {
        usize::from(self.is_openai())
    }

    pub(in crate::agent) fn body_with_instructions(
        self,
        model: &str,
        messages: &[Message],
        instructions: &str,
    ) -> Value {
        let projected;
        let effective = if messages
            .iter()
            .any(|m| matches!(m, Message::Checkpoint { .. }))
        {
            projected = compact::projection(messages);
            projected.as_slice()
        } else {
            messages
        };
        let mut rows = Vec::with_capacity(effective.len() + 1);
        match self {
            Self::OpenAiChat => rows.push(json!({"role":"system","content":instructions})),
            Self::OpenAiResponses => rows.push(responses::instructions_row(instructions)),
            Self::AnthropicMessages { .. } | Self::GeminiGenerateContent => {}
        }
        for message in effective {
            if let Message::ToolExchange { rows: exchange, .. } = message {
                // Every thinking block goes back unchanged, whatever the `thinking` setting:
                // models that think by default bind it to this history, and the API itself drops
                // (unbilled) blocks the current model cannot read. Blocks whose history changed
                // were already left out where it changed ([`context::thinking`]).
                rows.extend(exchange.iter().cloned());
                continue;
            }
            if let Message::UserMedia { text, parts } = message {
                rows.push(context::multimodal::encode_user_media(self, text, parts));
                continue;
            }
            let (role, text) = message.parts();
            rows.push(self.text_row(role, text));
        }
        match self {
            Self::OpenAiChat => json!({"model":model,"messages":rows}),
            Self::OpenAiResponses => responses::body(model, rows),
            Self::AnthropicMessages { adaptive_thinking } => {
                let system = json!([{"type":"text","text":instructions}]);
                let max_tokens =
                    transport::reasoning::anthropic_max_tokens(adaptive_thinking, false);
                let mut body =
                    json!({"model":model,"system":system,"messages":rows,"max_tokens":max_tokens});
                if adaptive_thinking {
                    // Adaptive models default to `display: "omitted"` (empty thinking text);
                    // summarized thinking is what the chat shows as reasoning.
                    body["thinking"] = json!({"type":"adaptive","display":"summarized"});
                }
                body
            }
            Self::GeminiGenerateContent => {
                json!({"systemInstruction":{"parts":[{"text":instructions}]},"contents":rows})
            }
        }
    }

    /// Select visible assistant text only. Tool payloads and opaque provider reasoning stay on their wire.
    pub(in crate::agent) fn public_text(self, data: &Value) -> String {
        match self {
            Self::OpenAiChat => openai_text(data.pointer("/choices/0/message/content")),
            Self::OpenAiResponses => responses::public_text(data),
            Self::AnthropicMessages { .. } => data["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|part| part["type"] == "text")
                .filter_map(|part| part["text"].as_str())
                .collect(),
            Self::GeminiGenerateContent => data
                .pointer("/candidates/0/content/parts")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|part| part["thought"] != true)
                .filter_map(|part| part["text"].as_str())
                .collect(),
        }
    }

    pub(in crate::agent) fn decode(self, data: &Value) -> Result<String> {
        let text = self.final_text(data)?;
        ensure!(!text.is_empty(), "Provider returned no assistant text");
        Ok(text)
    }

    /// The closing text of a turn that already ran tools. A model may end silently after its
    /// last tool result; the turn still succeeded, so empty text is not an error here.
    pub(in crate::agent) fn final_text(self, data: &Value) -> Result<String> {
        self.check_stop(data)?;
        let text = self.public_text(data);
        Ok(match self.cut_notice(data) {
            Some(notice) => format!("{text}{notice}").trim_start().to_owned(),
            None => text,
        })
    }
}

pub(in crate::agent) fn openai_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter(|p| p["type"].as_str().is_none_or(|k| k == "text"))
            .filter_map(|part| part["text"].as_str())
            .collect(),
        _ => String::new(),
    }
}
