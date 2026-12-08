use std::{
    path::Path,
    sync::{
        Mutex,
        mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    },
    time::Duration,
};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::{Event, Host, Session, emit};
use crate::acp::{ExternalMcpServer, build_mcp_servers};
use crate::direct::{
    State,
    workspace_tools::{ToolScope, ensure_active},
};

pub(super) struct ToolRequest {
    pub(super) sid: String,
    method: String,
    params: Value,
    reply: SyncSender<Result<Value>>,
}

impl Host {
    pub(super) fn select_external(&self, parameters: &Value) -> Vec<ExternalMcpServer> {
        approved_offers(&self.approved_mcp, &parameters["mcpServers"])
    }

    pub(super) fn scope(&self, sid: &str, session: &Session) -> Option<ToolScope> {
        let socket = self
            .workspace_connector
            .as_ref()
            .filter(|(root, _)| root == Path::new(&session.cwd))
            .map(|(_, socket)| socket.clone());
        if socket.is_none() && session.external.is_empty() && session.history.is_empty() {
            return None;
        }
        let can_bash =
            socket.is_some() && self.terminal_capability && Path::new("/bin/bash").is_file();
        let sid = sid.to_owned();
        let update_id = sid.clone();
        let requests = self.events.clone();
        let updates = self.events.clone();
        Some(ToolScope {
            harness: Some(self.harness.clone()),
            cwd: session.cwd.clone(),
            socket,
            external: session.external.clone(),
            can_bash,
            host_request: Box::new(move |method, params, state| {
                request_tool(&requests, &sid, method, params, state)
            }),
            update: Box::new(move |update| {
                updates
                    .send(Event::ToolUpdate(update_id.clone(), update))
                    .map_err(|_| anyhow::anyhow!("Editor disconnected"))
            }),
        })
    }

    pub(super) fn forward_tool(&mut self, request: ToolRequest) -> Result<()> {
        let pending = self
            .sessions
            .get(&request.sid)
            .and_then(|s| s.pending.as_ref());
        if pending.is_none_or(|p| p.cancelled) && request.method != "terminal/release" {
            let _ = request.reply.send(Err(anyhow::anyhow!("Turn cancelled")));
            return Ok(());
        }
        if request.method == crate::direct::compact::METHOD {
            let result = self.compact(&request.sid, &request.params, true);
            let _ = request.reply.send(result);
            return Ok(());
        }
        self.next_request += 1;
        let id = format!("tiny-tool-{}", self.next_request);
        emit(&json!({"jsonrpc":"2.0","id":id,"method":request.method,"params":request.params}))?;
        self.tool_requests.insert(self.next_request, request);
        Ok(())
    }

    pub(super) fn tool_response(&mut self, message: &Value) {
        let Some(id) = message["id"]
            .as_str()
            .and_then(|id| id.strip_prefix("tiny-tool-"))
            .and_then(|id| id.parse().ok())
        else {
            return;
        };
        if let Some(request) = self.tool_requests.remove(&id) {
            let reply = message
                .get("result")
                .cloned()
                .context("The editor rejected the tool request");
            let _ = request.reply.send(reply);
        }
    }
}

fn approved_offers(approved: &[ExternalMcpServer], offered: &Value) -> Vec<ExternalMcpServer> {
    let Some(offer) = offered.as_array() else {
        return Vec::new();
    };
    approved
        .iter()
        .filter(|server| {
            let approved = build_mcp_servers(None, None, std::slice::from_ref(*server));
            approved
                .get(0)
                .is_some_and(|approved| offer.contains(approved))
        })
        .cloned()
        .collect()
}

fn request_tool(
    events: &SyncSender<Event>,
    sid: &str,
    method: &str,
    mut params: Value,
    state: &Mutex<State>,
) -> Result<Value> {
    // Once a create request is sent, collect its ID even if a Stop arrives meanwhile so the
    // caller can release the terminal. Releases likewise always wait for acknowledgement.
    let cleanup = matches!(method, "terminal/create" | "terminal/release");
    if method != "terminal/release" {
        ensure_active(state)?;
    }
    params["sessionId"] = json!(sid);
    let (send, receive) = sync_channel(1);
    events
        .send(Event::ToolRequest(ToolRequest {
            sid: sid.to_owned(),
            method: method.to_owned(),
            params,
            reply: send,
        }))
        .map_err(|_| anyhow::anyhow!("Editor disconnected"))?;
    loop {
        match receive.recv_timeout(Duration::from_millis(50)) {
            Ok(reply) => return reply,
            Err(RecvTimeoutError::Timeout) if !cleanup => ensure_active(state)?,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => anyhow::bail!("Editor disconnected"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_can_select_only_exact_personal_mcp_wrappers() {
        let approved = vec![ExternalMcpServer {
            name: "docs".into(),
            command: "/personal/tinyeditor".into(),
            args: vec!["--mcp-server".into(), "docs".into()],
            env: Vec::new(),
        }];
        let offered = build_mcp_servers(None, None, &approved);
        assert_eq!(approved_offers(&approved, &offered).len(), 1);
        let mut tampered = offered;
        tampered[0]["env"] = json!([{"name":"TEST_KEY","value":"injected"}]);
        assert!(approved_offers(&approved, &tampered).is_empty());
        assert!(approved_offers(&approved, &Value::Null).is_empty());
    }
}
