//! Direct provider turns, with workspace tools mediated by the editor.
mod binding;
mod discover;
mod external;
pub use discover::discover_models;
mod history;
mod server;
#[cfg(test)]
mod tests;
mod transport;
mod workspace_tools;

use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::process::Child;
use std::sync::{Arc, Mutex};

pub use server::serve;

#[derive(Clone, Copy)]
pub enum Wire {
    OpenAiChat,
    AnthropicMessages,
    GeminiGenerateContent,
}

#[derive(Clone)]
pub enum Message {
    User(String),
    Assistant(String),
}

impl Message {
    fn parts(&self) -> (&str, &str) {
        match self {
            Self::User(text) => ("user", text),
            Self::Assistant(text) => ("assistant", text),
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
    start_inner(request, None, None, done)
}

fn start_inner(
    request: Request,
    tools: Option<workspace_tools::ToolScope>,
    binding: Option<Arc<binding::Binding>>,
    done: impl FnOnce(Result<String>) + Send + 'static,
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
                Some(scope) if matches!(request.wire, Wire::OpenAiChat) => {
                    workspace_tools::run(&request, scope, &worker)
                }
                _ => transport::send(&request, &worker),
            };
            done(result);
        })?;
    Ok(Turn(state))
}

impl Wire {
    fn body(self, model: &str, messages: &[Message]) -> Value {
        let rows = messages.iter().map(|message| {
            let (role, text) = message.parts();
            if matches!(self, Self::GeminiGenerateContent) {
                json!({"role": if role == "assistant" {"model"} else {"user"}, "parts":[{"text":text}]})
            } else { json!({"role":role,"content":text}) }
        }).collect::<Vec<_>>();
        match self {
            Self::OpenAiChat => json!({"model":model,"messages":rows}),
            Self::AnthropicMessages => json!({"model":model,"messages":rows,"max_tokens":4096}),
            Self::GeminiGenerateContent => json!({"contents":rows}),
        }
    }

    fn decode(self, data: &Value) -> Result<String> {
        let text = match self {
            Self::OpenAiChat => data
                .pointer("/choices/0/message/content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            wire => {
                let blocks = match wire {
                    Self::AnthropicMessages => data.get("content"),
                    _ => data.pointer("/candidates/0/content/parts"),
                };
                blocks
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter(|part| part.get("thought") != Some(&Value::Bool(true)))
                    .filter_map(|part| part.get("text").and_then(Value::as_str))
                    .collect()
            }
        };
        ensure!(!text.is_empty(), "Provider returned no assistant text");
        Ok(text)
    }
}
