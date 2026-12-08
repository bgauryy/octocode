//! The direct worker exposes its process-local conversations to the editor's ACP client.
use super::binding::Binding;
use super::{MAX_CONTEXT_BYTES, Message, Request, Turn, Wire, start_inner};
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

mod tools;
use tools::ToolRequest;

enum Event {
    Input(Incoming),
    End(io::Result<()>),
    Done(String, Result<String>),
    ToolRequest(ToolRequest),
    ToolUpdate(String, Value),
}

struct Pending {
    id: Value,
    user: String,
    turn: Turn,
    cancelled: bool,
    _write_lock: std::fs::File,
}

struct Session {
    cwd: String,
    history: Vec<Message>,
    pending: Option<Pending>,
    external: Vec<ExternalMcpServer>,
}

struct Host {
    wire: Wire,
    base_url: String,
    model: String,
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

fn chunk(id: &str, message: &Message) -> Result<()> {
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
                json!({"protocolVersion":1,"agentCapabilities":{"loadSession":true,"sessionCapabilities":{"list":{}}},"agentInfo":{"name":"Tiny Agent","version":env!("CARGO_PKG_VERSION")},"authMethods":[]})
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
                self.journal.write(&key, &cwd, &[], false)?;
                self.sessions.insert(
                    key.clone(),
                    Session {
                        cwd,
                        history: Vec::new(),
                        pending: None,
                        external,
                    },
                );
                json!({"sessionId":key})
            }
            "session/list" => {
                let cwd = super::history::workspace(p)?;
                json!({"sessions":self.journal.list(&cwd)?})
            }
            "session/load" => {
                let cwd = super::history::workspace(p)?;
                let external = self.select_external(p);
                let _lock = self.journal.lock(sid)?;
                let (history, interrupted) = self.journal.load(sid, &cwd)?;
                let session = self
                    .sessions
                    .entry(sid.to_owned())
                    .or_insert_with(|| Session {
                        cwd,
                        history: Vec::new(),
                        pending: None,
                        external: Vec::new(),
                    });
                ensure!(session.pending.is_none(), "Session has an active turn");
                session.history = history;
                session.external = external;
                for message in &session.history {
                    chunk(sid, message)?;
                }
                if interrupted {
                    chunk(
                        sid,
                        &Message::Assistant(
                            "The preceding request was interrupted. Its outcome is unknown.".into(),
                        ),
                    )?;
                }
                json!({})
            }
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

    fn prompt(&mut self, sid: &str, id: &Value, p: &Value) -> Result<()> {
        let scope = self
            .sessions
            .get(sid)
            .and_then(|session| self.scope(sid, session));
        let session = self.sessions.get_mut(sid).context("Unknown session")?;
        ensure!(session.pending.is_none(), "Session has an active turn");
        let mut text = String::new();
        for block in p["prompt"]
            .as_array()
            .context("Prompt must contain text blocks")?
        {
            ensure!(block["type"] == "text", "Only text prompts are supported");
            text.push_str(block["text"].as_str().context("Missing text")?);
        }
        ensure!(!text.trim().is_empty(), "Empty prompt");
        ensure!(
            self.secret.as_ref().is_none_or(|key| !text.contains(key)),
            "The prompt contains the provider credential"
        );
        ensure!(
            text.len()
                + session
                    .history
                    .iter()
                    .map(|m| m.parts().1.len())
                    .sum::<usize>()
                <= MAX_CONTEXT_BYTES,
            "Conversation exceeds context byte limit"
        );
        let write_lock = self.journal.lock(sid)?;
        let (committed, _) = self.journal.load(sid, &session.cwd)?;
        ensure!(
            committed.len() == session.history.len(),
            "Chat changed in another client. Reload before sending."
        );
        self.journal
            .write(sid, &session.cwd, &session.history, true)?;
        let mut messages = session.history.clone();
        messages.push(Message::User(text.clone()));
        let events = self.events.clone();
        let key = sid.to_owned();
        let turn = start_inner(
            Request {
                wire: self.wire,
                base_url: self.base_url.clone(),
                model: self.model.clone(),
                secret: self.secret.clone(),
                messages,
            },
            scope,
            Some(self.binding.clone()),
            move |result| {
                let _ = events.send(Event::Done(key, result));
            },
        )?;
        session.pending = Some(Pending {
            id: id.clone(),
            user: text,
            turn,
            cancelled: false,
            _write_lock: write_lock,
        });
        Ok(())
    }

    fn finish(&mut self, key: &str, result: Result<String>) -> Result<()> {
        self.tool_requests.retain(|_, request| request.sid != key);
        let session = self
            .sessions
            .get_mut(key)
            .context("Unknown completed session")?;
        let pending = session.pending.take().context("Missing completed turn")?;
        if pending.cancelled {
            return emit(&rpc::response(
                pending.id,
                json!({"stopReason":"cancelled"}),
            ));
        }
        match result {
            Ok(text) => {
                let message = Message::Assistant(text);

                session
                    .history
                    .extend([Message::User(pending.user), message.clone()]);
                self.journal
                    .write(key, &session.cwd, &session.history, false)?;
                chunk(key, &message)?;
                emit(&rpc::response(pending.id, json!({"stopReason":"end_turn"})))
            }
            Err(error) => emit(&rpc::error_response(
                pending.id,
                &RpcError::new(-32000, error.to_string()),
            )),
        }
    }
}

pub fn serve(
    wire: Wire,
    base_url: String,
    model: String,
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
        model,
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
                emit(
                    &json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":update}}),
                )?;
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
