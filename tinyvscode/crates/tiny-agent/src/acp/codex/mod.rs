//! A stdio ACP adapter for the installed Codex app-server, using an explicitly supplied API key.
mod bridge;
mod sessions;
#[cfg(test)]
mod tests;
use crate::rpc;
use std::collections::{BTreeMap, BTreeSet};

/// The initial choice and optional user-approved subset of the vendor catalog.
#[derive(Clone, Copy)]
pub struct ModelProfile<'a> {
    pub default: &'a str,
    pub allowed: &'a [String],
}
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{SyncSender, sync_channel},
};

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        crate::proc_group::kill_group(self.0.id());
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn call(
    to: &mut impl Write,
    from: &mut impl BufRead,
    id: u64,
    method: &str,
    params: &Value,
) -> Result<Value> {
    rpc::write_message(to, &json!({"id":id,"method":method,"params":params}))?;
    while let Some(line) = rpc::read_line(from)? {
        let msg: Value = serde_json::from_str(&line).context("Invalid Codex handshake message")?;
        if msg["id"].as_u64() == Some(id) && msg.get("method").is_none() {
            return msg
                .get("result")
                .cloned()
                .with_context(|| format!("Codex refused {method}"));
        }
        if msg.get("id").is_some() && msg.get("method").is_some() {
            rpc::write_message(
                to,
                &json!({"id":msg["id"],"error":{"code":-32601,"message":"Unsupported during initialization"}}),
            )?;
        }
    }
    bail!("Codex disconnected during {method}")
}

fn handshake(
    to: &mut impl Write,
    from: &mut impl BufRead,
    secret: &str,
) -> Result<BTreeMap<String, String>> {
    call(
        to,
        from,
        1,
        "initialize",
        &json!({"clientInfo":{"name":"tinyeditor","title":"Tinyeditor","version":env!("CARGO_PKG_VERSION")}}),
    )?;
    rpc::write_message(to, &json!({"method":"initialized"}))?;
    let login = call(
        to,
        from,
        2,
        "account/login/start",
        &json!({"type":"apiKey","apiKey":secret}),
    )?;
    ensure!(
        login["type"] == "apiKey",
        "Codex did not confirm API-key login"
    );
    let account = call(to, from, 3, "account/read", &json!({"refreshToken":false}))?;
    ensure!(
        account.pointer("/account/type").and_then(Value::as_str) == Some("apiKey"),
        "Codex account is not using the configured API key"
    );
    let mut models = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut page = json!({});
    loop {
        let response = call(to, from, 4, "model/list", &page)?;
        for entry in response["data"]
            .as_array()
            .context("Invalid Codex model catalog")?
        {
            if entry["hidden"] == true {
                continue;
            }
            let model = entry["model"]
                .as_str()
                .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
                .context("Invalid Codex model ID")?;
            let name = entry["displayName"]
                .as_str()
                .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
                .unwrap_or(model);
            ensure!(
                !model.contains(secret) && !name.contains(secret),
                "Invalid Codex model metadata"
            );
            models.insert(model.to_owned(), name.to_owned());
        }
        let Some(cursor) = response["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
            break;
        };
        ensure!(
            seen.insert(cursor.to_owned()),
            "Repeated Codex model catalog cursor"
        );
        page = json!({"cursor":cursor});
    }
    Ok(models)
}

enum Event {
    Editor(Value),
    Server(Value),
    End,
}

fn pump(reader: &mut impl BufRead, tx: &SyncSender<Event>, event: fn(Value) -> Event) {
    while let Ok(Some(line)) = rpc::read_line(reader) {
        let Ok(message) = serde_json::from_str(&line) else {
            break;
        };
        if tx.send(event(message)).is_err() {
            return;
        }
    }
    let _ = tx.send(Event::End);
}

pub fn serve(
    program: &Path,
    args: &[String],
    model: ModelProfile<'_>,
    secret: String,
    journal_dir: &Path,
    approved_mcp: &[crate::acp::ExternalMcpServer],
    revalidate: impl Fn() -> Result<Option<String>>,
) -> Result<()> {
    ensure!(!secret.trim().is_empty(), "A Codex API key is required");
    ensure!(
        args.is_empty(),
        "Codex API profiles use fixed app-server arguments"
    );
    ensure!(
        program.is_absolute(),
        "Codex requires a resolved executable path"
    );
    let sessions = sessions::Sessions::open(journal_dir, &secret, approved_mcp)?;
    run(
        program,
        sessions,
        secret,
        model,
        BufReader::new(io::stdin()),
        &mut io::stdout().lock(),
        revalidate,
    )
}

fn run(
    program: &Path,
    sessions: sessions::Sessions,
    secret: String,
    model: ModelProfile<'_>,
    mut input: impl BufRead + Send + 'static,
    editor: &mut impl Write,
    revalidate: impl Fn() -> Result<Option<String>>,
) -> Result<()> {
    let check = |expected: &str| {
        ensure!(
            revalidate().ok().flatten().as_deref() == Some(expected),
            "Codex profile or credential changed. Reconnect the chat"
        );
        Ok::<(), anyhow::Error>(())
    };
    check(&secret)?;
    let root = std::env::current_dir()?.canonicalize()?;
    let mut command = Command::new(program);
    crate::child_env::baseline(&mut command);
    crate::proc_group::own_group(&mut command);
    command
        .args([
            "app-server",
            "--listen",
            "stdio://",
            "-c",
            "cli_auth_credentials_store=\"ephemeral\"",
            "-c",
            "forced_login_method=\"api\"",
            "-c",
            "openai_base_url=\"https://api.openai.com/v1\"",
        ])
        .current_dir(&sessions.home)
        .env("CODEX_HOME", &sessions.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut process = Process(
        command
            .spawn()
            .context("Could not start Codex app-server")?,
    );
    let mut to = process.0.stdin.take().expect("piped Codex stdin");
    let mut from = BufReader::new(process.0.stdout.take().expect("piped Codex stdout"));
    let mut catalog = handshake(&mut to, &mut from, &secret)?;
    if !model.allowed.is_empty() {
        catalog.retain(|id, _| model.allowed.contains(id));
    }
    let (tx, rx) = sync_channel(4);
    let server_tx = tx.clone();
    std::thread::Builder::new()
        .name("codex-server-input".into())
        .spawn(move || pump(&mut from, &server_tx, Event::Server))?;
    std::thread::Builder::new()
        .name("codex-editor-input".into())
        .spawn(move || pump(&mut input, &tx, Event::Editor))?;
    let mut bridge = bridge::Bridge::new(root, model.default, secret, sessions);
    bridge.catalog = catalog;
    while let Ok(event) = rx.recv() {
        let responses = match event {
            Event::End => break,
            Event::Server(msg) => {
                if msg.get("id").is_some() && msg.get("method").is_some() {
                    check(bridge.credential())?;
                }
                bridge.server(&msg)?
            }
            Event::Editor(msg) => {
                if matches!(
                    msg["method"].as_str(),
                    Some(
                        "session/new"
                            | "session/load"
                            | "session/list"
                            | "session/prompt"
                            | "session/set_config_option"
                    )
                ) || matches!(
                    msg.pointer("/result/outcome/optionId")
                        .and_then(Value::as_str),
                    Some("allow" | "allow_session")
                ) {
                    check(bridge.credential())?;
                }
                bridge.editor(&msg)?
            }
        };
        for (destination, row) in responses {
            if destination == bridge::To::Server {
                rpc::write_message(&mut to, &row)?;
            } else {
                rpc::write_message(editor, &row)?;
            }
        }
    }
    Ok(())
}
