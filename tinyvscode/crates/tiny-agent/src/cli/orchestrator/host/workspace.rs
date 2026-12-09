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
