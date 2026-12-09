//! Resolve only the selected workspace's private editor endpoint and request real consent.
use std::io::BufReader;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::{LocalStream, rpc, socket};

pub(super) fn socket_for(home: &Path, cwd: &Path) -> Result<Option<PathBuf>> {
    let local = format!("{}-", socket::root_hash(cwd));
    let fallback = format!("{}-", socket::home_root_hash(home, cwd));
    Ok(socket::candidates(home, cwd)?.into_iter().find(|path| {
        let prefix = if path.parent() == Some(socket::run_dir(home).as_path()) {
            &local
        } else {
            &fallback
        };
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(prefix))
            && LocalStream::connect(path).is_ok()
    }))
}

pub(super) fn is_trusted_workspace(socket: &Path, cwd: &Path) -> bool {
    let Ok(mut stream) = LocalStream::connect(socket) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(2)));
    let req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": "context", "arguments": {} }
    });
    if rpc::write_message(&mut stream, &req).is_err() {
        return false;
    }
    let mut reader = BufReader::new(stream);
    let Ok(Some(line)) = rpc::read_line(&mut reader) else {
        return false;
    };
    let Ok(msg) = serde_json::from_str::<Value>(&line) else {
        return false;
    };
    let Some(text) = msg["result"]["content"][0]["text"].as_str() else {
        return false;
    };
    let Ok(ctx) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    ctx["restricted"] == false && ctx["root"].as_str().map(Path::new) == Some(cwd)
}

pub(super) fn prompt_window(
    mut stream: LocalStream,
    profile: &str,
    kind: crate::acp::PromptKind,
    title: &str,
    options: &[PermissionOption],
) -> Result<Option<String>> {
    let heading = match kind {
        crate::acp::PromptKind::Question => format!("{profile} · Question"),
        crate::acp::PromptKind::Permission => format!("{profile} · Tool approval"),
    };
    let buttons: Vec<Value> = options
        .iter()
        .enumerate()
        .map(|(i, opt)| json!({ "id": format!("choice_{i}"), "label": opt.name }))
        .collect();
    rpc::write_message(
        &mut stream,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": crate::mcp::SYSTEM_NOTIFY_METHOD,
            "params": {
                "title": heading,
                "body": title,
                "buttons": buttons
            }
        }),
    )?;
    let mut reader = BufReader::new(stream);
    let line = rpc::read_line(&mut reader)?.context("Editor disconnected before answering")?;
    let message: Value = serde_json::from_str(&line)?;
    let response = &message["result"];
    if response["isError"] == true {
        return Ok(None);
    }
    let text = response["content"][0]["text"].as_str().unwrap_or_default();
    let parsed: Value = serde_json::from_str(text)?;
    let chosen_idx = parsed["button"]
        .as_str()
        .and_then(|b| b.strip_prefix("choice_"))
        .and_then(|n| n.parse::<usize>().ok());
    Ok(chosen_idx
        .and_then(|i| options.get(i))
        .map(|opt| opt.option_id.clone()))
}

use super::{Consent, Event, Host, PermissionOption};

impl Host {
    pub(super) fn exec_hub_tasks(&self, payload: &Value) -> Result<Value> {
        let hub = crate::a2a::A2AHub::open(&self.home, &self.cwd)?;
        let caller = format!("agent-mcp:{}", self.id);
        let peer = crate::a2a::PeerContext {
            id: &caller,
            role: "orchestrator",
            model: None,
            secret: None,
        };
        hub.exec_tasks(&peer, payload)
    }

    pub(super) fn exec_hub_a2a(&self, payload: &Value) -> Result<Value> {
        let hub = crate::a2a::A2AHub::open(&self.home, &self.cwd)?;
        let caller = format!("agent-mcp:{}", self.id);
        let peer = crate::a2a::PeerContext {
            id: &caller,
            role: "orchestrator",
            model: None,
            secret: None,
        };
        hub.execute(&peer, payload)
    }

    pub(in crate::cli::orchestrator) fn consent(&mut self, token: u64, choice: Option<&str>) {
        if let (Some(pending), Some(client)) = (self.pending.as_mut(), self.client.as_ref())
            && !pending.cancelled
            && let Some(idx) = pending.permissions.iter().position(|p| p.token == token)
        {
            let consent = pending.permissions.swap_remove(idx);
            let _ = client.answer_permission(consent.request, choice);
        }
    }

    pub(super) fn ask(
        &mut self,
        request: u64,
        session: &str,
        kind: crate::acp::PromptKind,
        title: String,
        options: Vec<PermissionOption>,
    ) {
        let Some(client) = self.client.as_ref() else {
            return;
        };
        if !options.is_empty()
            && let (Some(pending), Some(socket)) = (self.pending.as_mut(), self.socket.as_ref())
            && pending.turn() == Some(session)
            && !pending.cancelled
            && let Ok(stream) = LocalStream::connect(socket)
            && let Ok(connection) = stream.try_clone()
        {
            self.next_consent += 1;
            let token = self.next_consent;
            pending.permissions.push(Consent {
                token,
                request,
                stream,
            });
            let tx = self.tx.clone();
            let profile = self.id.clone();
            std::thread::spawn(move || {
                let choice = prompt_window(connection, &profile, kind, &title, &options)
                    .ok()
                    .flatten();
                let _ = tx.send(Event::Consent { token, choice });
            });
        } else {
            let _ = client.answer_permission(request, None);
        }
    }
}

pub(super) struct ConnectorOnly;

pub(super) fn managed_servers(
    settings: &tiny_config::PersonalSettings,
    home: &Path,
    profile: &tiny_config::AgentProfile,
    relays: &mut std::collections::HashMap<String, crate::mcp_relay::Relay>,
) -> Result<Vec<crate::acp::ExternalMcpServer>> {
    use crate::launch::{granted, revision, server_connector};
    use std::collections::{HashSet, hash_map::Entry};
    use tiny_config::{AuthKind, McpTransport};

    let exe = std::env::current_exe()?;
    let mut active_keys = HashSet::new();
    let mut servers = Vec::new();
    for (id, spec) in &settings.config.mcp.servers {
        if !granted(Some(profile), id, spec) {
            continue;
        }
        let mut conn = server_connector(&exe, home, id, spec);
        if spec.transport == McpTransport::StreamableHttp && spec.auth == AuthKind::Env {
            let key = format!("{id}:{}", revision(spec));
            active_keys.insert(key.clone());
            let relay = match relays.entry(key) {
                Entry::Occupied(e) => e.into_mut(),
                Entry::Vacant(e) => e.insert(crate::mcp_relay::Relay::start(
                    home,
                    id.clone(),
                    spec.clone(),
                )?),
            };
            conn.env.push((
                "TINYEDITOR_MCP_RELAY".into(),
                relay.endpoint.to_string_lossy().into_owned(),
            ));
        }
        servers.push(conn);
    }
    relays.retain(|k, _| active_keys.contains(k));
    Ok(servers)
}

impl crate::acp::FsAccess for ConnectorOnly {
    fn read_text_file(
        &mut self,
        _path: &str,
        _line: Option<usize>,
        _limit: Option<usize>,
    ) -> Result<String> {
        anyhow::bail!("Use the workspace editor connector")
    }

    fn write_text_file(&mut self, _path: &str, _content: &str) -> Result<()> {
        anyhow::bail!("Use the workspace editor connector")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LocalListener;

    fn serve_context_once(sock: &Path, payload: Value) -> std::thread::JoinHandle<()> {
        let listener = LocalListener::bind(sock).expect("bind test socket");
        std::thread::spawn(move || {
            if let Ok(mut stream) = listener.accept() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let _ = rpc::read_line(&mut reader);
                let reply = json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "result": {
                        "content": [{ "type": "text", "text": payload.to_string() }]
                    }
                });
                let _ = rpc::write_message(&mut stream, &reply);
            }
        })
    }

    #[test]
    fn is_trusted_workspace_requires_unrestricted_matching_root() {
        let raw_base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/ws");
        std::fs::create_dir_all(&raw_base).unwrap();
        let base = raw_base.canonicalize().unwrap();
        let tmp = tempfile::tempdir_in(base).unwrap();
        let root = tmp.path().join("r");
        std::fs::create_dir_all(&root).unwrap();

        let ok_sock = tmp.path().join("ok.s");
        let h1 = serve_context_once(&ok_sock, json!({ "root": root, "restricted": false }));
        assert!(is_trusted_workspace(&ok_sock, &root));
        h1.join().unwrap();

        let rest_sock = tmp.path().join("no.s");
        let h2 = serve_context_once(&rest_sock, json!({ "root": root, "restricted": true }));
        assert!(!is_trusted_workspace(&rest_sock, &root));
        h2.join().unwrap();

        let other_sock = tmp.path().join("ot.s");
        let h3 = serve_context_once(
            &other_sock,
            json!({ "root": tmp.path().join("other"), "restricted": false }),
        );
        assert!(!is_trusted_workspace(&other_sock, &root));
        h3.join().unwrap();
    }
}
