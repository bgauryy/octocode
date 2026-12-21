//! `octocode-mcp mcp`: the MCP server over stdio. One native process serves
//! both protocol eras (a 2025-era client opens with `initialize`, a
//! 2026-07-28 client with `server/discover`) from the contract embedded in
//! this binary, so there is no second artifact to drift from the runtime.
mod handler;
mod listing;
mod progress;
mod protocol;
mod reply;
pub(super) mod resources;
mod signatures;
#[cfg(test)]
mod tests;
mod warm;

use handler::Handler;
use octocode_native::runtime::{HostOptions, ToolRuntime};
use octocode_runtime_base::config::RuntimeSurface;
use progress::McpPeer;
use protocol::{RequestIdKey, RpcError};
/// The Unix daemon (`serve::unix`) renders its replies off the reactor too.
#[cfg(unix)]
pub(super) use reply::off_reactor;
pub(super) use reply::reply;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio_util::sync::CancellationToken;
use warm::Warm;

/// How long a failed start waits for the client's first request.
const STARTUP_FAILURE_REPLY: Duration = Duration::from_secs(10);
/// How long shutdown waits for in-flight requests to unwind.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);
/// Bounded stdout writer queue depth for JSON-RPC responses and progress notifications.
const WRITER_QUEUE: usize = 256;
/// Maximum size of a single NDJSON request line on MCP stdio (64 MiB, matching LSP `MAX_MESSAGE_BYTES`).
const MAX_MCP_LINE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum McpLine {
    Eof,
    Line(String),
    TooLong,
    InvalidUtf8,
}

/// Read one NDJSON line of at most `limit` bytes from `reader`. Reads raw bytes
/// up to `\n` before UTF-8 decoding so a valid multi-byte codepoint straddling
/// byte `limit + 1` never fails with `InvalidData` before draining.
pub(super) async fn read_mcp_line_bounded<R>(reader: &mut R, limit: u64) -> std::io::Result<McpLine>
where
    R: tokio::io::AsyncBufRead + Unpin,
{
    use tokio::io::AsyncReadExt as _;
    let mut buf = Vec::new();
    let read = {
        let mut bounded = (&mut *reader).take(limit.saturating_add(1));
        bounded.read_until(b'\n', &mut buf).await?
    };
    if read == 0 {
        return Ok(McpLine::Eof);
    }
    if read as u64 <= limit {
        return Ok(match String::from_utf8(buf) {
            Ok(line) => McpLine::Line(line),
            Err(_) => McpLine::InvalidUtf8,
        });
    }
    if !buf.ends_with(b"\n") {
        drop(buf);
        loop {
            let chunk = reader.fill_buf().await?;
            if chunk.is_empty() {
                break;
            }
            if let Some(pos) = chunk.iter().position(|&byte| byte == b'\n') {
                reader.consume(pos + 1);
                break;
            }
            let len = chunk.len();
            reader.consume(len);
        }
    }
    Ok(McpLine::TooLong)
}

/// The MCP server's runtime host: this process's environment and directory.
pub(super) fn mcp_host() -> HostOptions {
    HostOptions {
        surface: RuntimeSurface::Mcp,
        ..HostOptions::default()
    }
}

/// Use exactly the same package and availability filter as tools/list.
pub(super) fn routing(runtime: &ToolRuntime, package: super::ToolPackage) -> String {
    let catalog = package.select(runtime.catalog());
    octocode_runtime_base::contracts::research_routing(&listing::available(&catalog))
}

/// A failed start answers the client's first request (its `initialize`) with
/// the reason, then exits, so the client shows why instead of a closed
/// connection. stderr keeps the same line for logs.
async fn fail_startup(message: &str) -> ! {
    use std::io::IsTerminal as _;
    let scrubbed = octocode_runtime_base::security::scrub_error_text(message);
    eprintln!("{scrubbed}");
    if std::io::stdin().is_terminal() {
        std::process::exit(1);
    }
    const MAX_STARTUP_LINE_BYTES: u64 = 64 * 1024;
    let reply = async {
        let mut reader = BufReader::new(tokio::io::stdin());
        loop {
            let mut line = String::new();
            let read = {
                use tokio::io::AsyncReadExt as _;
                let mut bounded = (&mut reader).take(MAX_STARTUP_LINE_BYTES + 1);
                bounded.read_line(&mut line).await
            };
            let Ok(bytes) = read else { break };
            if bytes == 0 || bytes as u64 > MAX_STARTUP_LINE_BYTES {
                break;
            }
            let id = serde_json::from_str::<Value>(&line)
                .ok()
                .and_then(|request| request.get("id").cloned())
                .filter(|id| id.is_string() || id.is_number());
            if let Some(id) = id {
                let error = json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32603, "message": scrubbed}});
                let mut stdout = std::io::stdout().lock();
                let _ = writeln!(stdout, "{error}").and_then(|()| stdout.flush());
                return;
            }
        }
    };
    let _ = tokio::time::timeout(STARTUP_FAILURE_REPLY, reply).await;
    // The stdin reader thread cannot be cancelled: leave without joining it.
    std::process::exit(1)
}

/// Resolves on the first SIGINT, SIGTERM or SIGHUP.
async fn termination() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut term), Ok(mut int), Ok(mut hup)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
            signal(SignalKind::hangup()),
        ) else {
            return std::future::pending().await;
        };
        tokio::select! {
            _ = term.recv() => {},
            _ = int.recv() => {},
            _ = hup.recv() => {},
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

fn encode_error(id: Value, error: &RpcError) -> Option<String> {
    serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": error,
    }))
    .ok()
}

fn encode_result(id: Value, result: &Value) -> Option<String> {
    serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    }))
    .ok()
}

type InFlightEntry = (CancellationToken, Arc<AtomicBool>);
type InFlightMap = Arc<Mutex<HashMap<RequestIdKey, InFlightEntry>>>;

/// Serve until the client closes stdin or the process is told to stop, then
/// cancel what is in flight and close the runtime, waiting at most the
/// grace period for it to unwind.
pub(super) async fn run(signatures: bool) -> ! {
    // Only `octocode-mcp` serves MCP: the graph distribution's selector
    // has no `mcp` command, so its graph tools are never listed.
    let package = super::ToolPackage::Research;
    octocode_engine::memory::MEMORY.sweep_expired_while_running();
    let runtime = match ToolRuntime::from_host(mcp_host()) {
        Ok(runtime) => Arc::new(runtime),
        Err(error) => {
            fail_startup(&format!("Server initialization failed: {}", error.message)).await
        }
    };
    // Before the tool list: it names the languages whose server resolves.
    super::keep_facts_for(&runtime);
    let warm = Arc::new(Warm::resolve(runtime.config()));
    let handler = {
        let catalog = package.select(runtime.catalog());
        let listed = listing::available(&catalog);
        octocode_runtime_base::contracts::mcp_presentation_for(|name| listed.contains(&name))
            .map_err(|error| error.to_string())
            .and_then(|presentation| listing::build(&presentation, &catalog))
            .and_then(|listing| {
                Handler::new(Arc::clone(&runtime), Arc::clone(&warm), listing, signatures)
            })
    };
    let handler = match handler {
        Ok(handler) => Arc::new(handler),
        Err(message) => fail_startup(&format!("Server initialization failed: {message}")).await,
    };

    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(WRITER_QUEUE);
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(mut line) = rx.recv().await {
            line.push('\n');
            if stdout.write_all(line.as_bytes()).await.is_err() {
                break;
            }
            if stdout.flush().await.is_err() {
                break;
            }
        }
    });

    let in_flight: InFlightMap = Arc::new(Mutex::new(HashMap::new()));
    let connected = Arc::new(AtomicBool::new(false));
    let mut tasks = tokio::task::JoinSet::new();
    let mut reader = BufReader::new(tokio::io::stdin());
    let term = termination();
    tokio::pin!(term);

    loop {
        while tasks.try_join_next().is_some() {}
        let line = tokio::select! {
            biased;
            () = &mut term => break,
            read = read_mcp_line_bounded(&mut reader, MAX_MCP_LINE_BYTES) => {
                match read {
                    Ok(McpLine::Eof) | Err(_) => break,
                    Ok(McpLine::Line(line)) => line,
                    Ok(McpLine::TooLong) => {
                        if let Some(encoded) = encode_error(
                            Value::Null,
                            &RpcError::invalid_request("Request exceeds maximum line size"),
                        ) {
                            let _ = tx.send(encoded).await;
                        }
                        continue;
                    }
                    Ok(McpLine::InvalidUtf8) => {
                        if let Some(encoded) =
                            encode_error(Value::Null, &RpcError::parse_error("Parse error"))
                        {
                            let _ = tx.send(encoded).await;
                        }
                        continue;
                    }
                }
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
            if let Some(encoded) = encode_error(Value::Null, &RpcError::parse_error("Parse error"))
            {
                let _ = tx.send(encoded).await;
            }
            continue;
        };
        if !message.is_object() {
            if let Some(encoded) =
                encode_error(Value::Null, &RpcError::invalid_request("Invalid Request"))
            {
                let _ = tx.send(encoded).await;
            }
            continue;
        }
        let Some(id) = message.get("id").cloned() else {
            // Notification: no `"id"` field, never receives a reply.
            if message.get("method").and_then(Value::as_str) == Some("notifications/cancelled")
                && let Some(key) = message
                    .get("params")
                    .and_then(|params| params.get("requestId"))
                    .and_then(RequestIdKey::from_value)
                && let Some((ct, suppressed)) = in_flight
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get(&key)
                    .cloned()
            {
                suppressed.store(true, Ordering::Release);
                ct.cancel();
            }
            continue;
        };
        let Some(method) = message
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            if let Some(encoded) = encode_error(id, &RpcError::invalid_request("Missing method")) {
                let _ = tx.send(encoded).await;
            }
            continue;
        };
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let ct = CancellationToken::new();
        let suppressed = Arc::new(AtomicBool::new(false));
        let key = RequestIdKey::from_value(&id);
        if let Some(ref key) = key {
            in_flight
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key.clone(), (ct.clone(), Arc::clone(&suppressed)));
        }

        let handler = Arc::clone(&handler);
        let tx_task = tx.clone();
        let in_flight_task = Arc::clone(&in_flight);
        let connected_task = Arc::clone(&connected);
        let runtime_task = Arc::clone(&runtime);
        let warm_task = Arc::clone(&warm);

        tasks.spawn(async move {
            let peer = McpPeer(tx_task.clone());
            let outcome = handler.handle_request(&method, params, &peer, ct).await;
            if let Some(ref key) = key {
                in_flight_task
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(key);
            }
            let ok = outcome.is_ok();
            if !suppressed.load(Ordering::Acquire) {
                let encoded = match &outcome {
                    Ok(result) => encode_result(id, result),
                    Err(error) => encode_error(id, error),
                };
                if let Some(encoded) = encoded {
                    let _ = tx_task.send(encoded).await;
                }
            }
            // After the first `initialize` or `server/discover` reply is queued,
            // run post-connect background hooks without delaying the handshake.
            if ok
                && matches!(method.as_str(), "initialize" | "server/discover")
                && !connected_task.swap(true, Ordering::AcqRel)
            {
                // GitHub tools still answer without a token, anonymously: the user's log
                // says so once the client is connected (the lookup reads the keychain and
                // may run `gh`, so it never delays `initialize`), and every anonymous
                // GitHub reply tells the agent.
                let check = Arc::clone(&runtime_task);
                tokio::spawn(async move {
                    if check.github_token_found().await == Some(false) {
                        for line in super::token_notice::startup_notice() {
                            eprintln!("[octocode-mcp] {line}");
                        }
                    }
                });
                // Warm the workspace's language servers in the background for
                // the session's first lspSearch.
                let prewarm = Arc::clone(&runtime_task);
                tokio::spawn(async move { warm_task.prewarm(&prewarm).await });
            }
        });
    }

    // Cancel all in-flight requests and unwind within SHUTDOWN_GRACE.
    for (ct, _) in in_flight
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .values()
    {
        ct.cancel();
    }
    let shutdown = async move {
        while tasks.join_next().await.is_some() {}
        runtime.close().await;
        drop(tx);
        let _ = writer.await;
    };
    if tokio::time::timeout(SHUTDOWN_GRACE, shutdown)
        .await
        .is_err()
    {
        eprintln!("[octocode-mcp] shutdown: in-flight requests did not unwind in time");
    }
    // Where stdin is not a reactor pipe (every platform but Linux, and any
    // stream that is not a FIFO), its blocking reader thread cannot be
    // cancelled: dropping the runtime would wait for it, so the process ends
    // here.
    std::process::exit(0)
}
