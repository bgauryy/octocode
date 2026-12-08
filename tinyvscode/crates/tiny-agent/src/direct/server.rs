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
mod prompt;
mod tools;
use tools::ToolRequest;

enum Event {
    Input(Incoming),
    End(io::Result<()>),
    Done(String, Result<(String, Vec<Value>)>),
    ToolRequest(ToolRequest),
    ToolUpdate(String, Value),
}

struct Pending {
    id: Value,
    turn: Turn,
    cancelled: bool,
    _write_lock: std::fs::File,
    display: Vec<Value>,
}

struct Session {
    model: String,
    cwd: String,
    history: Vec<Message>,
    pending: Option<Pending>,
    external: Vec<ExternalMcpServer>,
}

pub struct HarnessConfig {
    pub http_servers: Vec<String>,
    pub default_model: String,
    pub models: Vec<String>,
    pub personal_home: PathBuf,
}

struct Host {
    harness: Arc<HarnessConfig>,
    wire: Wire,
    base_url: String,
    secret: Option<String>,
    sessions: BTreeMap<String, Session>,
    events: SyncSender<Event>,
    initialized: bool,
    journal: super::history::History,
    binding: Arc<Binding>,
    approved_mcp: Vec<ExternalMcpServer>,
    workspace_connector: Option<(PathBuf, PathBuf)>,
    terminal_capability: bool,
    next_request: u64,
    tool_requests: BTreeMap<u64, ToolRequest>,
}

fn emit(value: &Value) -> Result<()> {
    Ok(rpc::write_message(&mut io::stdout().lock(), value)?)
}

fn public_update(event: &Value) -> bool {
    matches!(
        event["sessionUpdate"].as_str(),
        Some("agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update")
    )
}

fn chunk(id: &str, message: &Message) -> Result<()> {
    if matches!(message, Message::Checkpoint { .. }) {
        return Ok(());
    }
    if let Message::ToolExchange { display, .. } = message {
        for update in display.iter().filter(|event| public_update(event)) {
            emit(
                &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":id,"update":update}}),
            )?;
        }
        return Ok(());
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
                json!({"protocolVersion":1,"agentCapabilities":{"_meta":{"tinyeditor/sessionCompact":true},"loadSession":true,"sessionCapabilities":{"list":{}}},"agentInfo":{"name":"Tiny Agent","version":env!("CARGO_PKG_VERSION")},"authMethods":[]})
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
                self.journal.write(&key, &cwd, &[], false, &model)?;
                self.sessions.insert(
                    key.clone(),
                    Session {
                        model: model.clone(),
                        cwd,
                        history: Vec::new(),
                        pending: None,
                        external,
                    },
                );
                json!({"sessionId":key, "configOptions":self.harness.model_options(&model)})
            }
            "session/list" => {
                let cwd = super::history::workspace(p)?;
                self.journal.list(&cwd)?
            }
            "session/load" => {
                let cwd = super::history::workspace(p)?;
                let external = self.select_external(p);
                let _lock = self.journal.lock(sid)?;
                let (history, interrupted, model) = self.journal.load(sid, &cwd)?;
                let model = model.unwrap_or_else(|| self.harness.default_model.clone());
                let session = self
                    .sessions
                    .entry(sid.to_owned())
                    .or_insert_with(|| Session {
                        model: model.clone(),
                        cwd,
                        history: Vec::new(),
                        pending: None,
                        external: Vec::new(),
                    });
                ensure!(session.pending.is_none(), "Session has an active turn");
                session.model.clone_from(&model);
                session.history = history;
                session.external = external;
                for message in &session.history {
                    chunk(sid, message)?;
                }
                if interrupted {
                    chunk(sid, &Message::Assistant(super::compact::INTERRUPTED.into()))?;
                }
                json!({"configOptions":self.harness.model_options(&model)})
            }
            super::compact::METHOD => self.compact(sid, p, false)?,
            "session/set_config_option" => self.set_model(sid, p)?,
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
        secret,
        sessions: BTreeMap::new(),
        events: tx.clone(),
        initialized: false,
        journal,
        binding,
        approved_mcp,
        workspace_connector,
        terminal_capability: false,
        next_request: 0,
        tool_requests: BTreeMap::new(),
    };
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
    while let Ok(event) = rx.recv() {
        match event {
            Event::End(status) => return Ok(status?),
            Event::Done(key, result) => host.finish(&key, result)?,
            Event::ToolRequest(request) => host.forward_tool(request)?,
            Event::ToolUpdate(sid, update) => {
                if let Some(pending) = host.sessions.get_mut(&sid).and_then(|s| s.pending.as_mut())
                    && !pending.cancelled
                {
                    emit(
                        &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":update}}),
                    )?;
                    if public_update(&update) && update["status"] != "in_progress" {
                        pending.display.push(update);
                    }
                }
            }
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
                if let Some(turn) = params
                    .as_ref()
                    .and_then(|p| p["sessionId"].as_str())
                    .and_then(|sid| host.sessions.get_mut(sid))
                    .and_then(|s| s.pending.as_mut())
                {
                    turn.cancelled = true;
                    turn.turn.cancel();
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
