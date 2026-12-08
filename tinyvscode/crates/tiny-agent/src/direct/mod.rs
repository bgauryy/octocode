//! Direct provider turns, with workspace tools mediated by the editor.
mod binding;
mod cache;
mod compact;
mod discover;
mod external;
pub use discover::discover_models;
pub use external::probe_server;
mod history;
mod instructions;
mod server;
#[cfg(test)]
mod tests;
mod tool_wire;
mod transport;
mod workspace_tools;

use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::process::Child;
use std::sync::{Arc, Mutex};

pub use server::{HarnessConfig, serve};

#[derive(Clone, Copy)]
pub enum Wire {
    OpenAiChat,
    AnthropicMessages { adaptive_thinking: bool },
    GeminiGenerateContent,
}

#[derive(Clone, Debug)]
pub enum Message {
    User(String),
    Checkpoint {
        covered: usize,
        summary: String,
    },
    Assistant(String),
    ToolExchange {
        rows: Vec<Value>,
        display: Arc<[Value]>,
    },
}

impl Message {
    fn context_bytes(&self) -> usize {
        match self {
            Self::ToolExchange { rows, .. } => rows.iter().map(|row| row.to_string().len()).sum(),
            Self::Checkpoint { .. } => 0,
            Self::User(text) | Self::Assistant(text) => text.len(),
        }
    }

    fn parts(&self) -> (&str, &str) {
        match self {
            Self::User(text) => ("user", text),
            Self::Assistant(text) => ("assistant", text),
            Self::ToolExchange { .. } | Self::Checkpoint { .. } => ("exchange", ""),
        }
    }
}

pub struct Request {
    pub wire: Wire,
    pub base_url: String,
    pub model: String,
    pub secret: Option<String>,
    pub messages: Vec<Message>,
}

const MAX_CONTEXT_BYTES: usize = 4 << 20;
const MAX_RESPONSE_BYTES: usize = 4 << 20;

#[derive(Default)]
struct State {
    cancelled: bool,
    cache: cache::Usage,
    child: Option<Child>,
    tool_connection: Option<crate::LocalStream>,
    binding: Option<Arc<binding::Binding>>,
}

pub struct Turn(Arc<Mutex<State>>);

impl Turn {
    pub fn cancel(&self) {
        let mut state = self.0.lock().expect("turn state mutex");
        state.cancelled = true;
        if let Some(child) = state.child.as_mut() {
            let _ = child.kill();
        }
        if let Some(socket) = state.tool_connection.take() {
            let _ = socket.shutdown();
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub fn start(request: Request, done: impl FnOnce(Result<String>) + Send + 'static) -> Result<Turn> {
    start_inner(request, None, None, move |r| done(r.map(|(text, _)| text)))
}

fn start_inner(
    request: Request,
    tools: Option<workspace_tools::ToolScope>,
    binding: Option<Arc<binding::Binding>>,
    done: impl FnOnce(Result<(String, Vec<Value>)>) + Send + 'static,
) -> Result<Turn> {
    let state = Arc::new(Mutex::new(State {
        binding,
        ..State::default()
    }));
    let worker = Arc::clone(&state);
    std::thread::Builder::new()
        .name("direct-model-turn".into())
        .spawn(move || {
            let result = match tools {
                Some(scope) => workspace_tools::run(&request, scope, &worker),
                None => transport::send(&request, &worker).map(|text| (text, Vec::new())),
            };
            done(result);
        })?;
    Ok(Turn(state))
}

impl Wire {
    fn body(self, model: &str, messages: &[Message]) -> Value {
        self.body_with_instructions(model, messages, instructions::AGENT)
    }

    fn body_with_instructions(
        self,
        model: &str,
        messages: &[Message],
        instructions: &str,
    ) -> Value {
        let mut rows = Vec::with_capacity(messages.len() + 1);
        if matches!(self, Self::OpenAiChat) {
            rows.push(json!({"role":"system","content":instructions}));
        }
        for message in messages {
            if let Message::ToolExchange { rows: exchange, .. } = message {
                rows.extend(exchange.iter().cloned());
                continue;
            }
            let (role, text) = message.parts();
            let row = if matches!(self, Self::GeminiGenerateContent) {
                let role = if role == "assistant" { "model" } else { role };
                json!({"role":role,"parts":[{"text":text}]})
            } else {
                json!({"role":role,"content":text})
            };
            rows.push(row);
        }
        match self {
            Self::OpenAiChat => json!({"model":model,"messages":rows}),
            Self::AnthropicMessages { adaptive_thinking } => {
                // Anthropic hashes tools first, then system blocks. This breakpoint covers both.
                let system = json!([{"type":"text","text":instructions,"cache_control":{"type":"ephemeral"}}]);
                let mut body =
                    json!({"model":model,"system":system,"messages":rows,"max_tokens":4096});
                if adaptive_thinking {
                    body["thinking"] = json!({"type":"adaptive"});
                }
                body
            }
            Self::GeminiGenerateContent => {
                json!({"systemInstruction":{"parts":[{"text":instructions}]},"contents":rows})
            }
        }
    }

    /// Select visible assistant text only. Tool payloads and opaque provider reasoning stay on their wire.
    fn public_text(self, data: &Value) -> String {
        match self {
            Self::OpenAiChat => data
                .pointer("/choices/0/message/content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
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

    fn decode(self, data: &Value) -> Result<String> {
        self.check_stop(data)?;
        let text = self.public_text(data);
        ensure!(!text.is_empty(), "Provider returned no assistant text");
        Ok(text)
    }
}
