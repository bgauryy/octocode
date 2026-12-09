//! The direct worker exposes its process-local conversations to the editor's ACP client.
use super::binding::Binding;
use super::{Message, Turn, Wire};
use crate::acp::ExternalMcpServer;
use crate::rpc::{self, Incoming, RpcError};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{SyncSender, sync_channel},
    },
    time::SystemTime,
};

mod compact;
mod completion;
mod models;
mod plan;
mod prompt;
mod tools;
mod warm;
use tools::ToolRequest;

enum Event {
    Input(Incoming),
    End(io::Result<()>),
    Done(String, Result<(String, Vec<Value>)>),
    AuxDone(String, Value, Result<Value>),
    ToolRequest(ToolRequest),
    Round(String, Vec<Value>, bool, SyncSender<Result<()>>),
    ToolUpdate(String, Value),
    Delta(String, String),
    Thought(String, String),
}

struct Pending {
    id: Value,
    turn: Turn,
    cancelled: bool,
    streamed: bool,
    _write_lock: std::fs::File,
    display: Vec<Value>,
    partial_round: Option<usize>,
    /// Manual `/compact` requests (`id`, params) received during this turn; they run, and are
    /// answered, as soon as the turn ends instead of being refused.
    queued_compact: Vec<(Value, Value)>,
}

struct Session {
    model: String,
    cwd: String,
    history: Vec<Message>,
    pending: Option<Pending>,
    external: Vec<ExternalMcpServer>,
    permissions: Arc<std::sync::Mutex<super::permissions::SessionPermissions>>,
    cache_policy: super::CachePolicy,
}

#[derive(Default)]
pub struct HarnessConfig {
    pub anthropic_cache_one_hour: bool,
    pub max_turn_input_tokens: Option<u64>,
    pub max_turn_requests: Option<u32>,
    pub http_servers: Vec<String>,
    pub default_model: String,
    pub models: Vec<String>,
    pub personal_home: PathBuf,
}

struct Host {
    harness: Arc<HarnessConfig>,
    wire: Wire,
    base_url: String,
    secret: Option<zeroize::Zeroizing<String>>,
    sessions: BTreeMap<String, Session>,
    events: SyncSender<Event>,
    initialized: bool,
    journal: super::history::History,
    scanned_cold: bool,
    binding: Arc<Binding>,
    approved_mcp: Vec<ExternalMcpServer>,
    workspace_connector: Option<(PathBuf, PathBuf)>,
    terminal_capability: bool,
    next_request: u64,
    tool_requests: BTreeMap<u64, ToolRequest>,
    pinned_hot_mcp: BTreeMap<String, BTreeMap<String, u64>>,
    aux_turns: BTreeMap<String, Vec<(Value, Turn)>>,
}

fn emit(value: &Value) -> Result<()> {
    Ok(rpc::write_message(&mut io::stdout().lock(), value)?)
}

fn public_update(event: &Value) -> bool {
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

fn chunk(id: &str, message: &Message) -> Result<()> {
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

fn emit_update(id: &str, update: &Value) -> Result<()> {
    emit(
        &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":id,"update":update}}),
    )
}

impl Host {
    fn request(&mut self, id: &Value, method: &str, p: &Value) -> Result<Option<Value>> {
        let sid = p["sessionId"].as_str().unwrap_or_default();
        ensure!(
            method == "initialize" || self.initialized,
            "Initialize ACP first"
        );
        let result = match method {
            "initialize" => {
                ensure!(
                    p["protocolVersion"].as_u64() == Some(1),
                    "Unsupported ACP protocol version"
                );
                self.initialized = true;
                self.terminal_capability = p["clientCapabilities"]["terminal"] == true;
                json!({"protocolVersion":1,"agentCapabilities":{"_meta":{"tinyeditor/sessionCompact":true,"tinyeditor/sessionPermissions":true,"tinyeditor/sessionWarm":true,"tinyeditor/sessionSubagent":true,"tinyeditor/sessionFork":true},"loadSession":true,"sessionCapabilities":{"list":{}}},"agentInfo":{"name":"Tiny Agent","version":env!("CARGO_PKG_VERSION")},"authMethods":[]})
            }
            "session/new" => {
                let cwd = super::history::workspace(p)?;
                let external = self.select_external(p);
                let time = SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)?
                    .as_nanos();
                let key = format!(
                    "direct-{}-{time}-{}",
                    std::process::id(),
                    self.sessions.len()
                );
                let _lock = self.journal.lock(&key)?;
                let model = self.harness.default_model.clone();
                let cache_policy = if self.harness.anthropic_cache_one_hour {
                    super::CachePolicy::Long
                } else {
                    super::CachePolicy::Short
                };
                self.journal.write(&key, &cwd, &[], false, &model)?;
                self.sessions.insert(
                    key.clone(),
                    Session {
                        model: model.clone(),
                        cwd,
                        history: Vec::new(),
                        pending: None,
                        external,
                        permissions: Arc::default(),
                        cache_policy,
                    },
                );
                json!({"sessionId":key, "configOptions":self.harness.session_options(&model, cache_policy)})
            }
            "session/list" => {
                let cwd = super::history::workspace(p)?;
                let listing = self.journal.list(&cwd)?;
                if !self.scanned_cold {
                    self.scanned_cold = self.journal.start_archiving(&cwd);
                }
                listing
            }
            "session/load" => self.load_session(sid, p)?,
            super::compact::METHOD => match self.compact_or_queue(sid, id, p)? {
                Some(receipt) => receipt,
                None => return Ok(None),
            },
            super::permissions::METHOD => self.manage_permissions(sid, p)?,
            super::warm_follow::WARM_METHOD => {
                self.warm_prefix(sid, id)?;
                return Ok(None);
            }
            super::warm_follow::SUBAGENT_METHOD => {
                self.warm_subagent(sid, id, p)?;
                return Ok(None);
            }
            super::warm_follow::FORK_METHOD => self.fork_session(sid)?,
            "session/set_config_option" => self.set_config_option(sid, p)?,
            "session/prompt" => {
                self.prompt(sid, id, p)?;
                return Ok(None);
            }
            _ => {
                return Ok(Some(rpc::error_response(
                    id.clone(),
                    &RpcError::new(rpc::METHOD_NOT_FOUND, "Unknown method"),
                )));
            }
        };
        Ok(Some(rpc::response(id.clone(), result)))
    }

    fn load_session(&mut self, sid: &str, p: &Value) -> Result<Value> {
        let cwd = super::history::workspace(p)?;
        let external = self.select_external(p);
        let _lock = self.journal.lock(sid)?;
        let (history, interrupted, model) = self.journal.load(sid, &cwd)?;
        let model = model.unwrap_or_else(|| self.harness.default_model.clone());
        let restored_perms = super::permissions::SessionPermissions::restore(&history);
        let restored_cache =
            super::CachePolicy::restore(&history, self.harness.anthropic_cache_one_hour);
        let session = self
            .sessions
            .entry(sid.to_owned())
            .or_insert_with(|| Session {
                model: model.clone(),
                cwd,
                history: Vec::new(),
                pending: None,
                external: Vec::new(),
                permissions: Arc::default(),
                cache_policy: restored_cache,
            });
        ensure!(session.pending.is_none(), "Session has an active turn");
        session.model.clone_from(&model);
        session.history = history;
        session.external = external;
        session.cache_policy = restored_cache;
        *session
            .permissions
            .lock()
            .expect("session permissions mutex") = restored_perms;
        self.pinned_hot_mcp.remove(sid);
        for message in &session.history {
            chunk(sid, message)?;
        }
        if let Some(plan) = super::plan::replay(&session.history) {
            emit_update(sid, &plan)?;
        }
        if interrupted {
            chunk(sid, &Message::Assistant(super::compact::INTERRUPTED.into()))?;
        }
        Ok(json!({"configOptions":self.harness.session_options(&model, restored_cache)}))
    }
}

pub fn serve(
    wire: Wire,
    base_url: String,
    harness: HarnessConfig,
    secret: Option<String>,
    directory: PathBuf,
    approved_mcp: Vec<ExternalMcpServer>,
    revalidate: impl Fn() -> Result<Option<String>> + Send + Sync + 'static,
) -> Result<()> {
    let (journal, binding) = Binding::prepare(
        &super::history::History(directory),
        secret.as_deref(),
        revalidate,
    )?;
    let (tx, rx) = sync_channel(1);
    let workspace_connector = std::env::var_os(crate::socket::SOCKET_ENV)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|socket| {
            std::env::current_dir()?
                .canonicalize()
                .map(|cwd| (cwd, socket))
        })
        .transpose()?;
    let mut host = Host {
        wire,
        base_url,
        harness: Arc::new(harness),
        secret: secret.map(zeroize::Zeroizing::new),
        sessions: BTreeMap::new(),
        events: tx.clone(),
        initialized: false,
        scanned_cold: false,
        journal,
        binding,
        approved_mcp,
        workspace_connector,
        terminal_capability: false,
        next_request: 0,
        tool_requests: BTreeMap::new(),
        pinned_hot_mcp: BTreeMap::new(),
        aux_turns: BTreeMap::new(),
    };
    spawn_stdin_reader(tx)?;
    while let Ok(event) = rx.recv() {
        match event {
            Event::End(status) => return Ok(status?),
            Event::Done(key, result) => host.end_turn(&key, result)?,
            Event::AuxDone(sid, id, result) => {
                host.finish_aux(&sid, &id);
                match result {
                    Ok(value) => emit(&rpc::response(id, value))?,
                    Err(err) => emit(&rpc::error_response(
                        id,
                        &RpcError::new(rpc::INTERNAL_ERROR, format!("{err:#}")),
                    ))?,
                }
            }
            Event::Round(sid, rows, complete, reply) => {
                let result = host
                    .sessions
                    .get_mut(&sid)
                    .context("Unknown tool session")
                    .and_then(|session| session.record_round(&host.journal, &sid, rows, complete));
                let _ = reply.send(result);
            }
            Event::ToolRequest(request) => host.forward_tool(request)?,
            Event::Delta(sid, text) => host.delta(&sid, text)?,
            Event::Thought(sid, text) => host.thought(&sid, &text)?,
            Event::ToolUpdate(sid, update) => host.tool_update(&sid, update)?,
            Event::Input(Incoming::Response(response)) => host.tool_response(&response),
            Event::Input(Incoming::Request { id, method, params }) => {
                match host.request(&id, &method, &params.unwrap_or_default()) {
                    Ok(Some(reply)) => emit(&reply)?,
                    Ok(None) => {}
                    Err(error) => emit(&rpc::error_response(
                        id,
                        &RpcError::invalid_params(error.to_string()),
                    ))?,
                }
            }
            Event::Input(Incoming::Notification { method, params })
                if method == "session/cancel" =>
            {
                if let Some(sid) = params.as_ref().and_then(|p| p["sessionId"].as_str()) {
                    host.cancel_session(sid);
                }
            }
            Event::Input(Incoming::Invalid { id, error }) => {
                emit(&rpc::error_response(id, &error))?;
            }
            Event::Input(_) => {}
        }
    }
    Ok(())
}

fn spawn_stdin_reader(tx: SyncSender<Event>) -> Result<()> {
    std::thread::Builder::new()
        .name("direct-acp-input".into())
        .spawn(move || {
            let mut input = io::stdin().lock();
            let result = loop {
                match rpc::read_line(&mut input) {
                    Ok(Some(line)) => {
                        if tx.send(Event::Input(rpc::parse(&line))).is_err() {
                            return;
                        }
                    }
                    Ok(None) => break Ok(()),
                    Err(error) => break Err(error),
                }
            };
            let _ = tx.send(Event::End(result));
        })?;
    Ok(())
}
