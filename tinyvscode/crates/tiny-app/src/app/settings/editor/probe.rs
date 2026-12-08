//! Explicit MCP initialization and capability inspection. A probe never calls a tool.
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, ensure};
use serde_json::{Value, json};
use tiny_agent::{proc_group, rpc};
use tiny_config::{AuthKind, McpServerSpec};

pub(super) fn server(home: &Path, id: &str, spec: &McpServerSpec) -> Result<String> {
    ensure!(
        spec.env.is_empty(),
        "Migrate legacy environment values in Credentials before testing this server"
    );
    if spec.enabled != Some(true) && (!spec.env_refs.is_empty() || spec.auth != AuthKind::None) {
        anyhow::bail!("Enable this saved server before testing it with a credential");
    }
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args([
            "--test-mcp-server",
            id,
            &crate::agent::connections::revision(spec),
        ])
        .arg(home)
        .env_clear()
        .env("TINYEDITOR_HOME", home)
        .current_dir(home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for key in [
        "PATH",
        "HOME",
        "SystemRoot",
        "USERPROFILE",
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
    ]
    .into_iter()
    .chain(spec.api_key_env.as_deref())
    {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    proc_group::own_group(&mut command);
    let mut child = command.spawn().context("Could not start MCP probe")?;
    let input = child.stdin.take().expect("probe stdin is piped");
    let output = child.stdout.take().expect("probe stdout is piped");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(handshake(input, BufReader::new(output)));
    });
    let result = rx.recv_timeout(Duration::from_secs(8));
    proc_group::kill_group(child.id());
    let _ = child.kill();
    let _ = child.wait();
    result.context("MCP connection did not finish within eight seconds")?
}

fn handshake(mut input: impl Write, mut output: impl BufRead) -> Result<String> {
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"tinyeditor-settings","version":env!("CARGO_PKG_VERSION")}}});
    writeln!(input, "{init}")?;
    input.flush()?;
    let reply = response(&mut output, 1)?;
    let protocol = reply["protocolVersion"]
        .as_str()
        .context("MCP handshake returned no protocol")?;
    ensure!(
        tiny_agent::mcp::SUPPORTED_VERSIONS.contains(&protocol),
        "Server selected an unsupported MCP version"
    );
    let caps = reply["capabilities"]
        .as_object()
        .context("Server returned invalid capabilities")?;
    let known = ["tools", "resources", "prompts", "logging", "completions"]
        .into_iter()
        .filter(|key| caps.contains_key(*key))
        .collect::<Vec<_>>()
        .join(", ");
    writeln!(
        input,
        "{}",
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )?;
    input.flush()?;
    if !caps.contains_key("tools") {
        return Ok(format!("MCP {protocol} · capabilities: {known}"));
    }
    writeln!(
        input,
        "{}",
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}})
    )?;
    input.flush()?;
    let reply = response(&mut output, 2)?;
    let count = reply["tools"]
        .as_array()
        .context("Server did not return a tool list")?
        .len();
    let more = if reply["nextCursor"].as_str().is_some() {
        " on the first page"
    } else {
        ""
    };
    Ok(format!(
        "MCP {protocol} · capabilities: {known} · {count} tools{more}"
    ))
}

fn response(reader: &mut impl BufRead, id: u64) -> Result<Value> {
    while let Some(line) = rpc::read_line(reader)? {
        let msg: Value =
            serde_json::from_str(&line).map_err(|_| anyhow!("Invalid MCP JSON response"))?;
        if msg["id"].as_u64() == Some(id) {
            return msg
                .get("result")
                .cloned()
                .context("Server rejected the MCP request");
        }
    }
    anyhow::bail!("MCP server closed before responding")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_lists_tools_only_after_initialization() {
        let replies = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{\"tools\":{}}}}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"tools\":[]}}\n";
        let mut sent = Vec::new();
        assert!(
            handshake(&mut sent, &replies[..])
                .unwrap()
                .contains("0 tools")
        );
        let methods: Vec<_> = String::from_utf8(sent)
            .unwrap()
            .lines()
            .map(|line| {
                serde_json::from_str::<Value>(line).unwrap()["method"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert_eq!(
            methods,
            ["initialize", "notifications/initialized", "tools/list"]
        );
    }
}
