//! Resolve only the selected workspace's private editor endpoint and request real consent.
use std::io::BufReader;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{Value, json};
use tiny_agent::{LocalStream, rpc, socket};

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

pub(super) fn approve(mut stream: LocalStream, profile: &str, title: &str) -> Result<bool> {
    rpc::write_message(
        &mut stream,
        &json!({
            "jsonrpc":"2.0", "id":1, "method":"tools/call", "params":{
                "name":"notify","arguments":{
                    "title":"Agent tool approval",
                    "body":format!("{profile} requests permission to run this tool once.\n\n{title}"),
                    "buttons":[{"id":"allow","label":"Allow once"},{"id":"deny","label":"Deny"}]
                }
            }
        }),
    )?;
    let mut reader = BufReader::new(stream);
    let line = rpc::read_line(&mut reader)?.context("Editor disconnected before answering")?;
    let message: Value = serde_json::from_str(&line)?;
    let response = &message["result"];
    let text = response["content"][0]["text"].as_str().unwrap_or_default();
    Ok(response["isError"] != true
        && serde_json::from_str::<Value>(text).is_ok_and(|answer| answer["button"] == "allow"))
}

use super::{Consent, Event, Host, PermissionOption};

impl Host {
    pub(in crate::agent::agent_mcp) fn consent(&mut self, token: u64, choice: Option<&str>) {
        if let (Some(pending), Some(client)) = (self.pending.as_mut(), self.client.as_ref())
            && !pending.cancelled
            && pending
                .permission
                .as_ref()
                .is_some_and(|permission| permission.token == token)
            && let Some(consent) = pending.permission.take()
        {
            let _ = client.answer_permission(consent.request, choice);
        }
    }

    pub(super) fn ask(
        &mut self,
        request: u64,
        session: &str,
        title: String,
        options: Vec<PermissionOption>,
    ) {
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let allow = options.into_iter().find(|v| v.kind == "allow_once");
        if let (Some(pending), Some(socket), Some(allow)) =
            (self.pending.as_mut(), self.socket.as_ref(), allow)
            && pending.turn() == Some(session)
            && !pending.cancelled
            && pending.permission.is_none()
            && let Ok(stream) = LocalStream::connect(socket)
            && let Ok(connection) = stream.try_clone()
        {
            self.next_consent += 1;
            let token = self.next_consent;
            pending.permission = Some(Consent {
                token,
                request,
                stream,
            });
            let tx = self.tx.clone();
            let profile = self.id.clone();
            std::thread::spawn(move || {
                let choice = approve(connection, &profile, &title)
                    .unwrap_or(false)
                    .then_some(allow.option_id);
                let _ = tx.send(Event::Consent { token, choice });
            });
        } else {
            let _ = client.answer_permission(request, None);
        }
    }
}
