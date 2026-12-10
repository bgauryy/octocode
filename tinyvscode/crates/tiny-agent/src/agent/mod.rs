//! Built-in native coding agent (`OpenAI` · Anthropic · Gemini), structured around the five
//! control-loop stages: [`context`], [`providers`], [`governance`], [`tools`], and [`server`].

pub mod context;
pub mod governance;
pub mod providers;
pub mod server;
pub mod tools;

#[cfg(test)]
mod tests;

pub(in crate::agent) use context::{cache_policy, compact, instructions, warm_follow};
pub use context::{
    cache_policy::CachePolicy,
    envelope::{self, MessageEnvelope, MessageLevel},
};
pub use governance::permissions::{self, SessionPermissions};
pub(in crate::agent) use governance::{binding, history, plan, skill_receipt};
pub use providers::discover::discover_models;
#[cfg(test)]
pub(in crate::agent) use providers::stream;
pub(in crate::agent) use providers::{tool_wire, transport};
pub use server::{HarnessConfig, serve};
pub(in crate::agent) use tools as workspace_tools;
pub use tools::{LocalSkill, external::probe_server, local_skill_catalog, serve_workspace_skills};
pub(in crate::agent) use tools::{ask, external};

use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::process::Child;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
pub enum Wire {
    OpenAiChat,
    AnthropicMessages { adaptive_thinking: bool },
    GeminiGenerateContent,
}

#[derive(Clone, Debug)]
pub enum Message {
    User(String),
    UserMedia {
        text: String,
        parts: Arc<[context::multimodal::MediaPart]>,
    },
    Checkpoint {
        covered: usize,
        summary: String,
        bytes: Option<(usize, usize)>,
    },
    Assistant(String),
    ToolExchange {
        rows: Vec<Value>,
        display: Arc<[Value]>,
    },
}

impl Message {
    #[must_use]
    pub(in crate::agent) const fn is_user(&self) -> bool {
        matches!(self, Self::User(_) | Self::UserMedia { .. })
    }

    /// Trust/authority level of this conversation item.
    #[must_use]
    pub const fn level(&self) -> MessageLevel {
        match self {
            Self::User(_) | Self::UserMedia { .. } => MessageLevel::User,
            Self::Assistant(_) => MessageLevel::Assistant,
            Self::Checkpoint { .. } | Self::ToolExchange { .. } => MessageLevel::Untrusted,
        }
    }

    pub(in crate::agent) fn context_bytes(&self) -> usize {
        match self {
            Self::ToolExchange { rows, .. } => rows.iter().map(|row| row.to_string().len()).sum(),
            Self::Checkpoint { summary, .. } => envelope::wrap_untrusted_summary(summary).len(),
            Self::User(text) | Self::Assistant(text) => text.len(),
            Self::UserMedia { text, parts } => {
                text.len()
                    + parts
                        .iter()
                        .map(context::multimodal::MediaPart::context_bytes)
                        .sum::<usize>()
            }
        }
    }

    pub(in crate::agent) fn parts(&self) -> (&str, &str) {
        match self {
            Self::User(text) | Self::UserMedia { text, .. } => ("user", text),
            Self::Assistant(text) => ("assistant", text),
            Self::ToolExchange { .. } | Self::Checkpoint { .. } => ("exchange", ""),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::agent) enum TurnRole {
    #[default]
    Agent,
    Advisory,
    WarmSubagent,
    Prewarm,
}

#[derive(Clone, Default)]
pub struct TurnOptions {
    pub(in crate::agent) routing_key: Option<String>,
    pub(in crate::agent) one_hour: bool,
    pub(in crate::agent) cache_policy: CachePolicy,
    pub(in crate::agent) role: TurnRole,
}

pub struct Request {
    pub options: TurnOptions,
    pub wire: Wire,
    pub base_url: String,
    pub model: String,
    pub secret: Option<String>,
    pub messages: Vec<Message>,
}

pub(in crate::agent) const MAX_CONTEXT_BYTES: usize = 4 << 20;
pub(in crate::agent) const MAX_RESPONSE_BYTES: usize = 4 << 20;

pub(in crate::agent) type RoundWriter = Arc<dyn Fn(Vec<Value>, bool) -> Result<()> + Send + Sync>;
pub(in crate::agent) type PublicDelta = Arc<dyn Fn(String) -> Result<()> + Send + Sync>;

#[derive(Default)]
pub(in crate::agent) struct State {
    pub(in crate::agent) cancelled: bool,
    pub(in crate::agent) public_delta: Option<PublicDelta>,
    pub(in crate::agent) thought_delta: Option<PublicDelta>,
    pub(in crate::agent) round_writer: Option<RoundWriter>,
    pub(in crate::agent) cache: crate::usage::TurnUsage,
    pub(in crate::agent) child: Option<Child>,
    pub(in crate::agent) tool_connection: Option<crate::LocalStream>,
    pub(in crate::agent) binding: Option<Arc<binding::Binding>>,
    pub(in crate::agent) bg_terminals: std::collections::BTreeSet<String>,
    pub(in crate::agent) swarm_workers: Vec<Arc<Mutex<State>>>,
    pub(in crate::agent) swarm_calls: usize,
    /// File texts this turn read in full, for edit/write diff cards.
    pub(in crate::agent) texts: tools::Texts,
}

pub struct Turn(pub(in crate::agent) Arc<Mutex<State>>);

impl Turn {
    pub fn cancel(&self) {
        let workers = {
            let mut state = self.0.lock().expect("turn state mutex");
            state.cancelled = true;
            if let Some(child) = state.child.as_mut() {
                let _ = child.kill();
            }
            if let Some(socket) = state.tool_connection.take() {
                let _ = socket.shutdown();
            }
            std::mem::take(&mut state.swarm_workers)
        };
        for worker in workers {
            Self(worker).cancel();
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub fn start(request: Request, done: impl FnOnce(Result<String>) + Send + 'static) -> Result<Turn> {
    start_inner(request, None, None, None, None, move |r| {
        done(r.map(|(text, _)| text));
    })
}

pub(in crate::agent) fn start_inner(
    request: Request,
    tools: Option<workspace_tools::ToolScope>,
    binding: Option<Arc<binding::Binding>>,
    public_delta: Option<PublicDelta>,
    round_writer: Option<RoundWriter>,
    done: impl FnOnce(Result<(String, Vec<Value>)>) + Send + 'static,
) -> Result<Turn> {
    start_inner_with_thoughts(
        request,
        tools,
        binding,
        public_delta,
        None,
        round_writer,
        done,
    )
}

pub(in crate::agent) fn start_inner_with_thoughts(
    request: Request,
    tools: Option<workspace_tools::ToolScope>,
    binding: Option<Arc<binding::Binding>>,
    public_delta: Option<PublicDelta>,
    thought_delta: Option<PublicDelta>,
    round_writer: Option<RoundWriter>,
    done: impl FnOnce(Result<(String, Vec<Value>)>) + Send + 'static,
) -> Result<Turn> {
    let state = Arc::new(Mutex::new(State {
        public_delta,
        thought_delta,
        round_writer,
        binding,
        ..State::default()
    }));
    let worker = Arc::clone(&state);
    std::thread::Builder::new()
        .name("direct-model-turn".into())
        .spawn(move || {
            let result = match tools {
                Some(mut scope) if request.options.role == TurnRole::WarmSubagent => {
                    warm_follow::run_warm_subagent(&request, &mut scope, &worker)
                        .map(|text| (text, Vec::new()))
                }
                Some(scope) => workspace_tools::run(&request, scope, &worker),
                None => transport::send(&request, &worker).map(|text| (text, Vec::new())),
            };
            done(result);
        })?;
    Ok(Turn(state))
}

impl Wire {
    pub(in crate::agent) fn body(self, model: &str, messages: &[Message]) -> Value {
        self.body_with_instructions(model, messages, instructions::AGENT)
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
        if matches!(self, Self::OpenAiChat) {
            rows.push(json!({"role":"system","content":instructions}));
        }
        for message in effective {
            if let Message::ToolExchange { rows: exchange, .. } = message {
                let strip_thinking = matches!(
                    self,
                    Self::AnthropicMessages {
                        adaptive_thinking: false
                    }
                );
                for row in exchange {
                    if strip_thinking && row["role"] == "assistant" {
                        let mut cleaned = row.clone();
                        if let Some(parts) = cleaned["content"].as_array_mut() {
                            parts.retain(|p| {
                                !matches!(
                                    p["type"].as_str(),
                                    Some("thinking" | "redacted_thinking")
                                )
                            });
                        }
                        rows.push(cleaned);
                    } else {
                        rows.push(row.clone());
                    }
                }
                continue;
            }
            if let Message::UserMedia { text, parts } = message {
                rows.push(context::multimodal::encode_user_media(self, text, parts));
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
                let system = json!([{"type":"text","text":instructions}]);
                let max_tokens = if adaptive_thinking { 16384 } else { 8192 };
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
        self.check_stop(data)?;
        let text = self.public_text(data);
        ensure!(!text.is_empty(), "Provider returned no assistant text");
        Ok(text)
    }

    /// The closing text of a turn that already ran tools. A model may end silently after its
    /// last tool result; the turn still succeeded, so empty text is not an error here.
    pub(in crate::agent) fn final_text(self, data: &Value) -> Result<String> {
        self.check_stop(data)?;
        Ok(self.public_text(data))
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
