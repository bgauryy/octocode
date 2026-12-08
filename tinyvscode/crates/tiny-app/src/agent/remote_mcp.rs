//! Stdio to Streamable HTTP for request/response MCP servers. Auth goes through curl's stdin.
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

mod modern;
mod pump;
use pump::Process;

const LIMIT: usize = 16 * 1024 * 1024;

#[derive(Default)]
struct Session {
    id: Option<String>,
    protocol: Option<String>,
    mirror: modern::Mirror,
}

pub(super) fn run(url: &str, secret: impl Fn() -> Result<Option<String>>) -> Result<()> {
    run_io(
        url,
        secret,
        BufReader::new(std::io::stdin()),
        std::io::stdout().lock(),
        false,
    )
}

pub(super) fn run_io(
    url: &str,
    secret: impl Fn() -> Result<Option<String>>,
    stdin: impl BufRead + Send + 'static,
    stdout: impl Write,
    disconnect_cancels: bool,
) -> Result<()> {
    pump::run(url, secret, stdin, stdout, disconnect_cancels)
}

fn encode_replies(replies: Vec<Value>, key: Option<&str>) -> Result<Vec<Vec<u8>>> {
    replies
        .into_iter()
        .map(|value| {
            if let Some(k) = key.filter(|key| !key.is_empty())
                && contains_credential(&value, k)
            {
                bail!("MCP server echoed its credential");
            }
            let mut encoded = serde_json::to_vec(&value)?;
            encoded.push(b'\n');
            Ok(encoded)
        })
        .collect()
}

fn contains_credential(value: &Value, credential: &str) -> bool {
    match value {
        Value::String(text) => text.contains(credential),
        Value::Array(items) => items
            .iter()
            .any(|item| contains_credential(item, credential)),
        Value::Object(fields) => fields.iter().any(|(name, value)| {
            name.contains(credential) || contains_credential(value, credential)
        }),
        _ => false,
    }
}

impl Session {
    fn post(
        &mut self,
        url: &str,
        key: Option<&str>,
        message: &Value,
        process: &Process,
    ) -> Result<Vec<Value>> {
        let mut config = String::new();
        option(&mut config, "url", url)?;
        option(&mut config, "header", "Content-Type: application/json")?;
        option(
            &mut config,
            "header",
            "Accept: application/json, text/event-stream",
        )?;
        if let Some(k) = key {
            ensure!(
                !k.is_empty() && k.bytes().all(|b| b.is_ascii_graphic()),
                "Invalid MCP credential"
            );
            option(&mut config, "header", &format!("Authorization: Bearer {k}"))?;
        }
        let modern = modern::version(message);
        if let Some(version) = modern {
            self.mirror.headers(message, version, &mut config)?;
        } else {
            if let Some(session_id) = &self.id {
                option(
                    &mut config,
                    "header",
                    &format!("Mcp-Session-Id: {session_id}"),
                )?;
            }
            if let Some(version) = &self.protocol {
                option(
                    &mut config,
                    "header",
                    &format!("MCP-Protocol-Version: {version}"),
                )?;
            }
        }
        option(&mut config, "data-raw", &message.to_string())?;
        let limit = if message["method"] == "resources/read" {
            tiny_agent::mcp::version::SKILL_RESOURCE_FRAME_BYTES
        } else {
            LIMIT
        };
        let data = request(&config, process, limit)?;
        let (headers, body) = data
            .split_once("\r\n\r\n")
            .context("Invalid HTTP response")?;
        let status = headers
            .lines()
            .next()
            .and_then(|s| s.split_whitespace().nth(1))
            .and_then(|s| s.parse::<u16>().ok())
            .context("Missing HTTP status")?;
        if !(200..300).contains(&status) {
            return modern::http_failure(status, body, message);
        }
        let header = |key: &str| {
            headers
                .lines()
                .skip(1)
                .filter_map(|s| s.split_once(':'))
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v.trim())
        };
        let mut replies = if body.trim().is_empty() {
            Vec::new()
        } else if header("content-type").is_some_and(|s| s.starts_with("text/event-stream")) {
            sse(body)?
        } else {
            vec![serde_json::from_str(body).context("Invalid MCP response")?]
        };
        if modern.is_some() && message.get("id").is_some() {
            ensure!(
                replies.iter().any(|r| r.get("id") == message.get("id")
                    && (r.get("result").is_some() || r.get("error").is_some())),
                "Missing MCP HTTP response"
            );
            if message["method"] == "tools/list" {
                self.mirror.catalog(message, &mut replies)?;
            }
        }
        if message["method"] == "initialize" {
            self.id = header("mcp-session-id").map(str::to_owned);
            self.protocol = replies.iter().find_map(|val| {
                val.pointer("/result/protocolVersion")?
                    .as_str()
                    .map(str::to_owned)
            });
        }
        Ok(replies)
    }
}

fn sse(input: &str) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for event in input.replace("\r\n", "\n").split("\n\n") {
        let payload = event
            .lines()
            .filter_map(|s| s.strip_prefix("data:"))
            .map(str::trim_start)
            .collect::<Vec<_>>()
            .join("\n");
        if !payload.is_empty() {
            out.push(serde_json::from_str(&payload).context("Invalid MCP event data")?);
        }
    }
    Ok(out)
}

fn option(buf: &mut String, name: &str, value: &str) -> Result<()> {
    use std::fmt::Write as _;
    ensure!(
        !value.chars().any(char::is_control),
        "Invalid control character in transport option"
    );
    writeln!(
        buf,
        "{name} = \"{}\"",
        value.replace('\\', "\\\\").replace('"', "\\\"")
    )?;
    Ok(())
}

fn request(config: &str, process: &Process, limit: usize) -> Result<String> {
    #[cfg(unix)]
    let program = "/usr/bin/curl";
    #[cfg(windows)]
    let program =
        std::path::PathBuf::from(std::env::var_os("SystemRoot").context("Missing system root")?)
            .join("System32/curl.exe");
    let mut cmd = Command::new(program);
    tiny_agent::child_env::baseline(&mut cmd);
    cmd.args([
        "-q",
        "--silent",
        "--globoff",
        "--noproxy",
        "*",
        "--include",
        "--suppress-connect-headers",
        "--proto",
        "=https,http",
        "--max-time",
        "120",
        "--config",
        "-",
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    let (mut input, output) = process.spawn(&mut cmd)?;
    let result = (|| {
        input.write_all(config.as_bytes())?;
        drop(input);
        let mut data = Vec::new();
        output.take((limit + 1) as u64).read_to_end(&mut data)?;
        ensure!(data.len() <= limit, "MCP reply exceeds transport limit");
        String::from_utf8(data).context("MCP response is not UTF-8")
    })();
    process.finish(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn events_and_auth_stay_in_their_frames() {
        assert_eq!(
            sse("event: message\r\ndata: {\"id\":2}\r\n\r\n").unwrap()[0]["id"],
            2
        );
        assert!(option(&mut String::new(), "header", "token\r\nextra: header").is_err());
    }

    #[test]
    fn a_response_cannot_echo_a_credential_by_using_json_escapes() {
        let credential = r#"key\with"quotes"#;
        let reply = serde_json::json!({"result":{"content": [credential]}});
        assert!(encode_replies(vec![reply], Some(credential)).is_err());
    }
}
