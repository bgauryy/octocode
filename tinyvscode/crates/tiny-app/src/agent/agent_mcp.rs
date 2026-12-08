//! An opt-in MCP interface to one personal agent profile in the invoking workspace.
mod host;
mod protocol;

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::sync::mpsc::{self, SyncSender};

use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value, json};
use tiny_agent::acp::AcpEvent;
use tiny_agent::{mcp, rpc};
use tiny_config::{AgentKind, PersonalSettings};

enum Event {
    Input(rpc::Incoming),
    Agent(AcpEvent),
    Consent { token: u64, choice: Option<String> },
    End(io::Result<()>),
}

pub(crate) fn run(mut args: impl Iterator<Item = OsString>, home: &Path) -> Result<()> {
    let id = args
        .next()
        .and_then(|id| id.into_string().ok())
        .context("Select a personal API agent profile")?;
    ensure!(
        args.next().is_none(),
        "Usage: tinyeditor --agent-mcp PROFILE"
    );
    let home = home
        .canonicalize()
        .context("Resolve the personal profile folder")?;
    let workspace = std::env::current_dir()?.canonicalize()?;
    let settings = PersonalSettings::load(&home)?;
    let profile = settings
        .config
        .agent
        .profiles
        .get(&id)
        .context("Unknown personal API profile")?;
    ensure!(
        matches!(profile.kind, AgentKind::Api | AgentKind::Codex),
        "Select an API or Codex app-server profile"
    );

    let (tx, rx) = mpsc::sync_channel(32);
    let mut state = host::Host::new(id, home, workspace, settings, tx.clone());
    std::thread::spawn(move || read_input(&tx));
    let mut output = io::stdout().lock();
    for event in &rx {
        let reply = match event {
            Event::Input(message) => input(&mut state, message),
            Event::Agent(event) => state.agent_event(event),
            Event::Consent { token, choice } => {
                state.consent(token, choice.as_deref());
                None
            }
            Event::End(result) => return result.map_err(Into::into),
        };
        if let Some(reply) = reply {
            rpc::write_message(&mut output, &reply)?;
        }
    }
    Ok(())
}

fn read_input(tx: &SyncSender<Event>) {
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
}

fn input(state: &mut host::Host, message: rpc::Incoming) -> Option<Value> {
    let method = match &message {
        rpc::Incoming::Notification { method, params }
            if matches!(
                method.as_str(),
                "notifications/cancelled" | "$/cancelRequest"
            ) =>
        {
            let field = if method == "$/cancelRequest" {
                "id"
            } else {
                "requestId"
            };
            state.cancel_request(
                params
                    .as_ref()
                    .and_then(|p| p.get(field))
                    .filter(|v| !v.is_null()),
            );
            return None;
        }
        rpc::Incoming::Request { method, .. } => method.clone(),
        _ => String::new(),
    };
    match mcp::answer_common(message) {
        mcp::Step::Silent => None,
        mcp::Step::Reply(mut response) => {
            if let Some(result) = response.get_mut("result") {
                protocol::describe(&method, result);
            }
            Some(response)
        }
        mcp::Step::Call { id, params } => call(state, id, &params),
    }
}

fn call(state: &mut host::Host, id: Value, params: &Map<String, Value>) -> Option<Value> {
    let modern = mcp::version::mode(&id, "tools/call", params).ok()?;
    let result = protocol::Command::parse(params).map(|command| {
        state.call(
            host::Reply {
                id: id.clone(),
                modern,
            },
            command,
        )
    });
    match result {
        Ok(reply) => reply,
        Err(error) => Some(rpc::error_response(id, &error)),
    }
}

fn result(value: Value, modern: bool, error: bool) -> Value {
    let mut result = json!({
        "content":[{"type":"text","text":value.to_string()}],
        "isError":error
    });
    result["structuredContent"] = value;
    if modern {
        result["resultType"] = json!("complete");
    }
    result
}
