use std::{
    path::Path,
    sync::{
        Mutex,
        mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    },
    time::Duration,
};

use anyhow::Result;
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

    pub(super) fn ensure_pinned_hot_mcp(&mut self, sid: &str) {
        if self.pinned_hot_mcp.contains_key(sid) {
            return;
        }
        let Some(session) = self.sessions.get(sid) else {
            return;
        };
        let now = crate::direct::external::receipts::now_unix_secs();
        let mut hot = crate::direct::external::receipts::hot_in_workspace(&session.cwd, now);
        for (rev, ts) in crate::direct::external::receipts::hot_from_history(&session.history, now)
        {
            let entry = hot.entry(rev).or_insert(0);
            *entry = (*entry).max(ts);
        }
        self.pinned_hot_mcp.insert(sid.to_owned(), hot);
    }

    pub(super) fn scope(&self, sid: &str, session: &Session) -> ToolScope {
        let socket = self
            .workspace_connector
            .as_ref()
            .filter(|(root, _)| root == Path::new(&session.cwd))
            .map(|(_, socket)| socket.clone());
        let can_bash = socket.is_some()
            && self.terminal_capability
            && crate::direct::workspace_tools::resolve_shell_runner().is_some();
        let hot_mcp = self.pinned_hot_mcp.get(sid).cloned().unwrap_or_default();
        let sid = sid.to_owned();
        let update_id = sid.clone();
        let requests = self.events.clone();
        let updates = self.events.clone();
        ToolScope {
            client_name: format!("Tiny Agent · {sid}"),
            selected_skill: None,
            harness: Some(self.harness.clone()),
            cwd: session.cwd.clone(),
            socket,
            external: session.external.clone(),
            hot_mcp,
            can_bash,
            permissions: std::sync::Arc::clone(&session.permissions),
            host_request: Box::new(move |method, params, state| {
                request_tool(&requests, &sid, method, params, state)
            }),
            update: Box::new(move |update| {
                updates
                    .send(Event::ToolUpdate(update_id.clone(), update))
                    .map_err(|_| anyhow::anyhow!("Editor disconnected"))
            }),
        }
    }

    pub(super) fn forward_tool(&mut self, mut request: ToolRequest) -> Result<()> {
        let pending = self
            .sessions
            .get(&request.sid)
            .and_then(|s| s.pending.as_ref());
        if pending.is_none_or(|p| p.cancelled)
            && !matches!(
                request.method.as_str(),
                "terminal/release" | "terminal/kill"
            )
        {
            let _ = request.reply.send(Err(anyhow::anyhow!("Turn cancelled")));
            return Ok(());
        }
        if request.method == crate::direct::compact::METHOD {
            let result = self.compact(&request.sid, &request.params, true);
            let _ = request.reply.send(result);
            return Ok(());
        }
        if request.method == crate::direct::context::thinking_cut::METHOD {
            let result = self.cut_thinking(&request.sid, &request.params);
            let _ = request.reply.send(result);
            return Ok(());
        }
        if request.method == crate::direct::plan::METHOD {
            let result = self.update_plan(&request.sid, &request.params);
            let _ = request.reply.send(result);
            return Ok(());
        }
        self.next_request += 1;
        let id = format!("tiny-tool-{}", self.next_request);
        request.params["sessionId"] = json!(&request.sid);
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
            let reply = if let Some(result) = message.get("result") {
                Ok(result.clone())
            } else {
                let detail = message
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .map(|msg| {
                        msg.chars()
                            .filter(|c| !c.is_control())
                            .take(256)
                            .collect::<String>()
                    })
                    .filter(|s| !s.is_empty());
                Err(anyhow::anyhow!(match detail {
                    Some(msg) => format!("The editor rejected the tool request: {msg}"),
                    None => "The editor rejected the tool request".to_owned(),
                }))
            };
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
    params: Value,
    state: &Mutex<State>,
) -> Result<Value> {
    // Once a create request is sent, collect its ID even if a Stop arrives meanwhile so the
    // caller can release the terminal. Releases likewise always wait for acknowledgement.
    let cleanup = matches!(
        method,
        "terminal/create" | "terminal/kill" | "terminal/release"
    );
    if !matches!(method, "terminal/kill" | "terminal/release") {
        ensure_active(state)?;
    }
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
    fn internal_plan_request_does_not_mix_session_routing_into_the_tool_arguments() {
        let (events, incoming) = sync_channel(1);
        let state = Mutex::new(State::default());
        let args = json!({"entries":[]});
        std::thread::scope(|scope| {
            let reply = scope.spawn(|| {
                request_tool(
                    &events,
                    "fixture",
                    crate::direct::plan::METHOD,
                    args.clone(),
                    &state,
                )
            });
            let Event::ToolRequest(request) = incoming.recv().unwrap() else {
                panic!("Expected an internal tool request");
            };
            assert_eq!(request.sid, "fixture");
            assert_eq!(request.params, args);
            request.reply.send(Ok(json!({"updated":true}))).unwrap();
            assert_eq!(reply.join().unwrap().unwrap()["updated"], true);
        });
    }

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
