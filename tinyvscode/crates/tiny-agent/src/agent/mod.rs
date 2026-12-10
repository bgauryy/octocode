//! Built-in native coding agent (`OpenAI` Chat and Responses · Anthropic · Gemini), structured
//! around the five control-loop stages: [`context`], [`providers`], [`governance`], [`tools`],
//! and [`server`].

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
pub use providers::transport::reasoning::Reasoning;
pub(in crate::agent) use providers::{tool_wire, transport};
pub use server::{HarnessConfig, serve};
pub(in crate::agent) use tools as workspace_tools;
pub use tools::{LocalSkill, external::probe_server, local_skill_catalog, serve_workspace_skills};
pub(in crate::agent) use tools::{ask, external};

use anyhow::Result;
use serde_json::Value;
use std::process::Child;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
pub enum Wire {
    OpenAiChat,
    /// `OpenAI` Responses, stateless (`store: false`): each round's output items, encrypted
    /// reasoning included, go back unchanged ([`providers::responses`]).
    OpenAiResponses,
    AnthropicMessages {
        adaptive_thinking: bool,
    },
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
    pub(in crate::agent) reasoning: Reasoning,
    /// The session's previous request, to find what changed since ([`context::thinking_cut`]).
    pub(in crate::agent) previous: Option<Arc<context::thinking_cut::Sent>>,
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
/// Sends one ephemeral `session/update` (retry notices) from the turn thread to the client.
pub(in crate::agent) type Notice = Arc<dyn Fn(Value) -> Result<()> + Send + Sync>;

/// A provider retry backoff: `pending` while it runs; `now` (set by `_tinyeditor/retry/now`)
/// ends it at once.
#[derive(Default, Clone, Copy)]
pub(in crate::agent) struct RetryGate {
    pub(in crate::agent) pending: bool,
    pub(in crate::agent) now: bool,
}

/// Stops one worker of a running `swarm` call by its worker id.
pub(in crate::agent) type SwarmStop = Arc<dyn Fn(&str) -> Result<()> + Send + Sync>;

/// A turn's live output channels: answer text, reasoning text and status notices.
#[derive(Default)]
pub(in crate::agent) struct Sinks {
    pub public: Option<PublicDelta>,
    pub thought: Option<PublicDelta>,
    pub notice: Option<Notice>,
}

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
    /// Whether this turn's workspace is attached and trusted (not restricted), which lets the
    /// agent run commands, codemods, skills and MCP calls without asking.
    pub(in crate::agent) trusted: bool,
    /// When the turn's thread started, for live elapsed time.
    pub(in crate::agent) started: Option<std::time::Instant>,
    pub(in crate::agent) notice: Option<Notice>,
    /// The running `swarm` call (`toolCallId`) and how to stop one of its workers by id.
    pub(in crate::agent) swarm_stop: Option<(String, SwarmStop)>,
    pub(in crate::agent) retry: RetryGate,
    /// Steer messages the user sent during this turn, not yet given to the model.
    pub(in crate::agent) steer: Vec<String>,
    /// File texts this turn read in full, for edit/write diff cards.
    pub(in crate::agent) texts: tools::Texts,
    /// The provider refused this turn's reasoning fields once; later requests leave them out.
    pub(in crate::agent) reasoning_refused: bool,
    /// This turn's last request as sent, which the session compares the next turn against.
    pub(in crate::agent) sent: Option<Arc<context::thinking_cut::Sent>>,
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
    let sinks = Sinks {
        public: public_delta,
        ..Sinks::default()
    };
    start_inner_with_thoughts(request, tools, binding, sinks, round_writer, done)
}

pub(in crate::agent) fn start_inner_with_thoughts(
    request: Request,
    tools: Option<workspace_tools::ToolScope>,
    binding: Option<Arc<binding::Binding>>,
    sinks: Sinks,
    round_writer: Option<RoundWriter>,
    done: impl FnOnce(Result<(String, Vec<Value>)>) + Send + 'static,
) -> Result<Turn> {
    let state = Arc::new(Mutex::new(State {
        public_delta: sinks.public,
        thought_delta: sinks.thought,
        notice: sinks.notice,
        round_writer,
        binding,
        started: Some(std::time::Instant::now()),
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
