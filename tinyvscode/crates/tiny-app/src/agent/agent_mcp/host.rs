//! Bridge MCP requests to one supervised ACP agent, multiplexing cancellation and consent.
use std::path::PathBuf;
use std::sync::mpsc::SyncSender;

use anyhow::{Result, bail};
use serde_json::{Value, json};
use tiny_agent::LocalStream;
use tiny_agent::acp::{
    AcpCapabilities, AcpClient, AcpEvent, FsAccess, PermissionOption, SpawnOptions,
};
use tiny_agent::rpc;
use tiny_config::{AgentKind, PersonalSettings};

use super::{Event, protocol::Command, result};

mod models;
mod transcript;
mod workspace;
use transcript::{Message, Transcripts};

pub(super) struct Reply {
    pub(super) id: Value,
    pub(super) modern: bool,
}

impl Reply {
    fn send(&self, value: Value, error: bool) -> Value {
        rpc::response(self.id.clone(), result(value, self.modern, error))
    }

    fn error(&self, message: &str) -> Value {
        self.send(json!({"message":message}), true)
    }
}

struct Pending {
    reply: Reply,
    command: Command,
    transcript: Vec<Message>,
    cancelled: bool,
    permission: Option<Consent>,
    session_ready: bool,
}

struct Consent {
    token: u64,
    request: u64,
    stream: LocalStream,
}

impl Drop for Consent {
    fn drop(&mut self) {
        let _ = self.stream.shutdown();
    }
}

impl Pending {
    fn turn(&self) -> Option<&str> {
        match &self.command {
            Command::Prompt { session, .. } => Some(session),
            _ => None,
        }
    }

    fn chunk(&mut self, session: &str, role: &'static str, text: String) {
        let wanted = self.turn() == Some(session)
            || matches!(&self.command, Command::Load(id) if id == session);
        if !wanted || self.cancelled {
            return;
        }
        self.transcript.push(Message { role, text });
    }

    fn result(self, summary: Value, transcripts: &mut Transcripts) -> Value {
        self.reply
            .send(transcripts.first(summary, self.transcript), false)
    }
}

pub(super) struct Host {
    id: String,
    home: PathBuf,
    cwd: PathBuf,
    settings: PersonalSettings,
    tx: SyncSender<Event>,
    client: Option<AcpClient>,
    capabilities: Option<AcpCapabilities>,
    loaded: Option<String>,
    models: Option<tiny_agent::acp::ModelOptions>,
    pending: Option<Pending>,
    socket: Option<PathBuf>,
    next_consent: u64,
    transcripts: Transcripts,
}

impl Host {
    pub(super) fn new(
        id: String,
        home: PathBuf,
        cwd: PathBuf,
        settings: PersonalSettings,
        tx: SyncSender<Event>,
    ) -> Self {
        Self {
            id,
            home,
            cwd,
            settings,
            tx,
            client: None,
            capabilities: None,
            loaded: None,
            models: None,
            pending: None,
            socket: None,
            next_consent: 0,
            transcripts: Transcripts::default(),
        }
    }

    pub(super) fn call(&mut self, reply: Reply, command: Command) -> Option<Value> {
        match &command {
            Command::Profile => {
                let profile = &self.settings.config.agent.profiles[&self.id];
                Some(reply.send(
                    json!({
                        "profile":self.id,
                        "kind":profile.kind,
                        "models":profile.models,
                        "defaultModel":profile.default_model,
                        "workspace":self.cwd
                    }),
                    false,
                ))
            }
            Command::Cancel(session) => {
                if self.pending.as_ref().and_then(Pending::turn) == Some(session.as_str()) {
                    self.cancel_current();
                    Some(reply.send(json!({"cancelled":true}), false))
                } else {
                    Some(reply.error("There is no pending prompt for this session"))
                }
            }
            Command::TranscriptPage(cursor) => Some(self.transcripts.page(cursor).map_or_else(
                    || reply.error("Transcript continuation expired. Load the session again to read its saved transcript without inference."),
                |page| reply.send(page, false),
            )),
            _ if self.pending.is_some() => Some(reply.error("A chat operation is already running")),
            Command::Models(session) | Command::SetModel { session, .. }
                if self.loaded.as_deref() != Some(session) => Some(reply.error("Create or load this session before accessing its model")),
            Command::Compact { session, .. } if self.loaded.as_deref() != Some(session) => Some(reply.error("Load the chat before compacting its context")),
            Command::Models(session) => Some(reply.send(self.session_models(session), false)),
            Command::SetModel {model, ..} if !self.can_select_model(model) =>
                Some(reply.error("Model is unavailable in this session. Check agent_session_models for available choices.")),
            Command::Prompt { session, .. } if self.loaded.as_deref() != Some(session) => {
                Some(reply.error("Create or load this session before prompting"))
            }
            _ => {
                self.pending = Some(Pending {
                    reply,
                    command,
                    transcript: Vec::new(),
                    cancelled: false,
                    permission: None,
                    session_ready: false,
                });
                if self.client.is_none() {
                    if self.launch().is_err() {
                        return self.fail("Could not start the selected agent profile");
                    }
                    return None;
                }
                self.dispatch()
            }
        }
    }

    fn launch(&mut self) -> Result<()> {
        let profile = &self.settings.config.agent.profiles[&self.id];
        let executable = std::env::current_exe()?;
        let mut options = SpawnOptions::new(executable.to_string_lossy(), self.cwd.clone(), false);
        options.args = Some(vec![
            "--agent-api".into(),
            self.id.clone(),
            super::super::connections::revision(profile),
            self.home.to_string_lossy().into_owned(),
        ]);
        options.pass_env = super::super::connections::profile_environment(profile);
        self.socket = workspace::socket_for(&self.home, &self.cwd)?;
        if profile.kind == AgentKind::Api {
            options.socket.clone_from(&self.socket);
            // Only the built-in agent can require consent on every external tool call.
            options.external_mcp_servers =
                super::super::connect_cli::profile_servers(&self.settings, &self.home, profile)?;
            for server in &options.external_mcp_servers {
                let spec = &self.settings.config.mcp.servers[&server.name];
                options.pass_env.extend(spec.api_key_env.iter().cloned());
            }
            options.env =
                super::super::connections::relay_environment(&options.external_mcp_servers);
        }
        let send = self.tx.clone();
        self.client = Some(AcpClient::spawn(
            options,
            Box::new(ConnectorOnly),
            move |event| {
                let _ = send.send(Event::Agent(event));
            },
        )?);
        Ok(())
    }

    fn dispatch(&mut self) -> Option<Value> {
        let caps = self.capabilities.as_ref()?;
        let client = self.client.as_ref()?;
        let result = match &self.pending.as_ref()?.command {
            Command::New => client.new_session(),
            Command::List if caps.can_list_sessions => client.list_sessions(),
            Command::Load(session) if caps.can_load_session => client.load_session(session),
            Command::Prompt { session, text } => client.prompt(session, text),
            Command::Compact { session, summary } if caps.can_compact_session => {
                client.compact(session, summary)
            }
            Command::SetModel { session, model } => {
                client.set_model(session, self.models.as_ref()?, model)
            }
            _ => return self.fail("The selected profile does not support this chat operation"),
        };
        result
            .err()
            .and_then(|_| self.fail("The agent connection closed"))
    }

    fn fail(&mut self, message: &str) -> Option<Value> {
        self.pending.take().map(|p| p.reply.error(message))
    }

    pub(super) fn cancel_request(&mut self, id: Option<&Value>) {
        if self.pending.as_ref().is_some_and(|p| {
            id.is_none_or(|id| tiny_agent::mcp::request_ids_match(&p.reply.id, id))
        }) {
            self.cancel_current();
        }
    }

    fn cancel_current(&mut self) {
        if let (Some(pending), Some(client)) = (self.pending.as_mut(), self.client.as_ref())
            && let Some(session) = pending.turn()
        {
            let _ = client.cancel(session);
            pending.cancelled = true;
            if let Some(consent) = pending.permission.take() {
                let _ = client.answer_permission(consent.request, None);
            }
        }
    }

    pub(super) fn agent_event(&mut self, event: AcpEvent) -> Option<Value> {
        match event {
            AcpEvent::Initialized(caps) => {
                self.capabilities = Some(caps);
                self.dispatch()
            }
            AcpEvent::SessionReady { session_id } => {
                let pending = self.pending.as_mut()?;
                match &pending.command {
                    Command::New => {},
                    Command::Load(id) if id == &session_id => {},
                    _ => return None,
                }
                pending.session_ready = true;
                self.loaded = Some(session_id);
                self.models = None;
                None
            }
            AcpEvent::Models { session_id, options, ack } => self.model_update(&session_id, options, ack),
            AcpEvent::ModelError { session_id, .. } if self.setting_model(&session_id) => {
                self.loaded = None;
                self.models = None;
                self.fail("The agent could not confirm the model change. Reload the session to check its current model.")
            }
            AcpEvent::ContextCompacted { session_id, result } => {
                if !matches!(self.pending.as_ref().map(|p| &p.command), Some(Command::Compact { session, .. }) if session == &session_id) { return None; }
                let reply = self.pending.take()?.reply;
                Some(match result { Ok(value) => reply.send(value, false), Err(error) => reply.error(&error) })
            }
            AcpEvent::SessionListError(message) if matches!(self.pending.as_ref().map(|p| &p.command), Some(Command::List)) => self.fail(&message),
            AcpEvent::SessionsListed{sessions,unreadable} if matches!(self.pending.as_ref().map(|p| &p.command), Some(Command::List)) => self.pending.take().map(|pending| {
                let sessions: Vec<_> = sessions.into_iter().map(|session| {
                    json!({"sessionId":session.id,"title":session.title,"updatedAt":session.updated_at})
                }).collect();
                let mut result=json!({"sessions":sessions});
                if unreadable>0 {result["unreadableSessions"]=json!(unreadable);}
                pending.reply.send(result, false)
            }),
            AcpEvent::PermissionRequest { request_id, session_id, title, options } => {
                self.ask(request_id, &session_id, title, options);
                None
            }
            AcpEvent::AgentChunk { session_id, text } => {
                self.pending.as_mut()?.chunk(&session_id, "assistant", text);
                None
            }
            AcpEvent::ThoughtChunk { session_id, text } => {
                self.pending.as_mut()?.chunk(&session_id,"summary",text);
                None
            }
            AcpEvent::ToolCall {session_id, update} => {
                if let Some(text) = transcript::tool_receipt(&update) {
                    self.pending.as_mut()?.chunk(&session_id,"tool",text);
                }
                None
            }
            AcpEvent::UserChunk { session_id, text } => {
                self.pending.as_mut()?.chunk(&session_id, "user", text);
                None
            }
            AcpEvent::TurnFinished { session_id, stop_reason, cache_read } => {
                if self.pending.as_ref()?.turn() != Some(session_id.as_str()) {
                    return None;
                }
                let pending = self.pending.take()?;
                let reason = if pending.cancelled { "cancelled" } else { &stop_reason };
                let mut result = json!({"sessionId":session_id,"stopReason":reason});
                if let Some((tokens, reports, responses)) = cache_read {
                    result["cacheUsage"] = json!({
                        "reportedReadTokens":tokens,"readReports":reports,"responses":responses
                    });
                }
                Some(pending.result(result, &mut self.transcripts))
            }
            AcpEvent::AuthenticationRequired(_) => self.fail("The agent profile requires authentication"),
            AcpEvent::Error(_) => self.fail("The agent rejected the requested chat operation"),
            AcpEvent::Exited(_) => {
                self.client = None;
                self.capabilities = None;
                self.loaded = None;
                self.models = None;
                self.fail("The selected agent process exited")
            }
            _ => None,
        }
    }
}

struct ConnectorOnly;

impl FsAccess for ConnectorOnly {
    fn read_text_file(
        &mut self,
        _path: &str,
        _line: Option<usize>,
        _limit: Option<usize>,
    ) -> Result<String> {
        bail!("Use the workspace editor connector")
    }

    fn write_text_file(&mut self, _path: &str, _content: &str) -> Result<()> {
        bail!("Use the workspace editor connector")
    }
}
