//! One connection: read the request line, run it, write the reply.

use super::{Daemon, MAX_REQUEST_BYTES};
use crate::cli::output::Printed;
use crate::cli::serve::pool::{ManagedRuntime, RuntimeLease};
use crate::cli::serve::runs_on_server;
use crate::cli::serve::unix::frames::{
    Backlog, Frames, Gone, MCP, MCP_ERROR, PREWARM, progress_scope,
};
use crate::cli::serve::unix::identity::own_process_identity;
use crate::cli::serve::unix::read_line_bounded;
use crate::cli::serve::unix::surface::Surface;
use octocode_native::runtime::RuntimeError;
use octocode_native::runtime::error::McpResult;
use octocode_runtime_base::config::OutputMcpResult;
use octocode_runtime_base::id::ToolId;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Await `work` while its progress and heartbeats go to the client as
/// frames, unless the client leaves first: it never writes after its
/// request, so a read that returns (end of stream on Ctrl-C or exit) means
/// it left, as does a client that takes no byte for the frames' silence.
/// Then the frames still queued are dropped, `cancel` runs, the cancelled
/// work drains, and the result is `None`. A result is followed by the
/// progress the client was not yet sent, so the caller's reply comes last.
pub(in crate::cli::serve::unix) async fn attended<T>(
    work: impl std::future::Future<Output = T>,
    client: &mut (impl tokio::io::AsyncRead + Unpin),
    frames: &mut Frames<impl tokio::io::AsyncWrite + Unpin>,
    backlog: &Backlog,
    cancel: impl FnOnce(),
) -> Option<T> {
    use tokio::io::AsyncReadExt;
    tokio::pin!(work);
    let mut probe = [0u8; 1];
    let ran = tokio::select! {
        ran = frames.run(work.as_mut(), backlog) => ran,
        _ = client.read(&mut probe) => Err(Gone),
    };
    match ran {
        Ok(result) => frames.drain(backlog).await.ok().map(|()| result),
        Err(Gone) => {
            cancel();
            let _ = work.await;
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::cli::serve::unix) enum Outcome {
    /// Closed, timed out, or left before sending a complete request line.
    Silent,
    /// Handled `{"stop": true}` control frame (no execution slot needed).
    Stop,
    /// Read and answered a tool/prewarm/JSON request.
    Asked,
}

enum ReplyFrame {
    Json(Value),
    RawLine(Vec<u8>),
}

/// One connection: read the request line, run it on the runtime of the
/// client's directory and environment in the client's output mode, and
/// write the printed call back. A request this server cannot answer as the
/// client would run it gets a `fallback` reply, so the client runs it in
/// process. A [`STOP`](super::super::sockets::STOP) request stops the server.
/// `asked` runs once a non-stop request line is read. Whether the client asked
/// anything: `false` for a connection that closed without a request line,
/// or sent none before the server began to leave.
#[cfg(test)]
pub(in crate::cli::serve::unix) async fn handle(
    daemon: &Daemon,
    stream: tokio::net::UnixStream,
    id: String,
    asked: impl FnOnce(),
) -> bool {
    handle_with_window(daemon, stream, id, daemon.pace.silence, true, asked).await
        != Outcome::Silent
}

pub(in crate::cli::serve::unix) async fn handle_with_window(
    daemon: &Daemon,
    stream: tokio::net::UnixStream,
    id: String,
    header_window: std::time::Duration,
    peer_verified: bool,
    asked: impl FnOnce(),
) -> Outcome {
    use tokio::io::BufReader;
    let (read, write) = stream.into_split();
    let mut reader = BufReader::new(read);
    let deadline = tokio::time::Instant::now() + header_window;
    let line = tokio::select! {
        res = tokio::time::timeout_at(deadline, read_line_bounded(&mut reader, MAX_REQUEST_BYTES)) => {
            res.ok().flatten()
        }
        () = daemon.leaving() => None,
    };
    let Some(line) = line else {
        return Outcome::Silent;
    };
    let request = serde_json::from_str::<Value>(&line);
    if let Ok(request) = &request
        && request["stop"] == true
    {
        if request["drain"] == true && peer_verified {
            daemon.wait_for_stop(write);
        }
        daemon.stop.notify_one();
        return Outcome::Stop;
    }
    if !peer_verified {
        return Outcome::Silent;
    }
    asked();
    // The language servers of every server process of this user share one
    // memory budget; refresh socket liveness and count when due.
    daemon.refresh_socket_metadata();
    let mut frames = Frames::new(write, daemon.pace);
    let reply = match request {
        Ok(mut request) => {
            let answered = answer(daemon, &mut request, &id, &mut reader, &mut frames).await;
            let Some(reply) = answered else {
                return Outcome::Asked;
            };
            reply
        }
        Err(_) => ReplyFrame::Json(json!({ "fallback": "the request was not JSON" })),
    };
    match reply {
        ReplyFrame::Json(value) => {
            let _ = frames.send(&value).await;
        }
        ReplyFrame::RawLine(raw) => {
            let _ = frames.send_raw_line(raw).await;
        }
    }
    Outcome::Asked
}

/// What a request asks of the runtime it names.
enum Asked {
    /// Run `tool` on `input`; the CLI surface also names its output mode.
    Tool {
        tool: String,
        json_out: bool,
        input: Value,
    },
    /// Warm the workspace's language servers ([`PREWARM`]).
    Prewarm,
}

/// The reply to `request`: the call as printed with the notices it raised
/// (CLI), or as an MCP result (MCP), or a `fallback`; `None` when the
/// client left before it.
async fn answer(
    daemon: &Daemon,
    request: &mut Value,
    id: &str,
    client: &mut (impl tokio::io::AsyncRead + Unpin),
    frames: &mut Frames<impl tokio::io::AsyncWrite + Unpin>,
) -> Option<ReplyFrame> {
    // Its progress goes to the client as frames while it runs; the other
    // notices it raises, and only those, go in its reply.
    let (notices, backlog) = progress_scope();
    let left = std::cell::Cell::new(false);
    let running = std::cell::RefCell::new(None::<std::sync::Arc<ManagedRuntime>>);
    let work = async {
        let queue_deadline = tokio::time::Instant::now() + daemon.pace.silence.saturating_mul(2);
        let Ok(Ok(_exec_permit)) = tokio::time::timeout_at(
            queue_deadline,
            std::sync::Arc::clone(&daemon.exec_slots).acquire_owned(),
        )
        .await
        else {
            return Some(ReplyFrame::Json(json!({
                "fallback": "the warm server is at execution capacity"
            })));
        };
        if left.get() {
            return None;
        }
        let (lease, surface, asked) = match served(daemon, request).await {
            Ok(served) => served,
            Err(reason) => return Some(ReplyFrame::Json(json!({ "fallback": reason }))),
        };
        // A client that left while its runtime was built asked for nothing.
        if left.get() {
            return None;
        }
        let Asked::Tool {
            tool,
            json_out,
            input,
        } = asked
        else {
            lease.prewarm_lsp_workspace(&tokio::runtime::Handle::current());
            return Some(ReplyFrame::Json(json!({ "prewarmed": true })));
        };
        // The client's directory, which `served` read.
        let cwd = request["cwd"].as_str().map(PathBuf::from);
        let runtime = &*lease;
        let mcp_format = runtime.config().resolved.output.mcp_result;
        let needs_query = match surface {
            Surface::Cli => !json_out,
            Surface::Mcp => mcp_format == OutputMcpResult::Text,
        };
        let query = if needs_query {
            input.clone()
        } else {
            Value::Null
        };
        let admitted = match surface {
            Surface::Cli => runtime.admit(id.to_owned()),
            Surface::Mcp => runtime.admit_with(id.to_owned(), None),
        };
        let result = match admitted {
            Err(error) => Err(error),
            Ok(admission) => {
                *running.borrow_mut() = Some(std::sync::Arc::clone(lease.managed()));
                let channel = match surface {
                    Surface::Cli => octocode_native::runtime::Channel::Cli,
                    Surface::Mcp => octocode_native::runtime::Channel::Mcp,
                };
                let call = runtime.execute(admission, tool.clone(), input, channel);
                notices.run(call).await
            }
        };
        // Rendered off the reactor, which keeps serving the other
        // connections meanwhile.
        let rendered = crate::cli::mcp_server::off_reactor(move || match surface {
            Surface::Cli => ReplyFrame::Json(
                Printed::finish(&tool, result, json_out, &query, cwd.as_deref()).to_json(),
            ),
            // The text the in-process MCP server sends, from the same
            // function in the session's `output.mcpResult` format; its
            // notices stay on the server.
            Surface::Mcp => mcp_reply(
                crate::cli::mcp_server::reply(&tool, result, mcp_format, &query),
                mcp_format,
            ),
        })
        .await;
        Some(match rendered {
            Some(ReplyFrame::Json(mut reply)) if surface == Surface::Cli => {
                reply["notices"] = json!(notices.notices());
                ReplyFrame::Json(reply)
            }
            Some(frame) => frame,
            None => ReplyFrame::Json(json!({ "fallback": "the warm server is stopping" })),
        })
    };
    let cancel = || {
        left.set(true);
        if let Some(managed) = running.borrow().as_ref() {
            managed.runtime.requests.cancel(id);
        }
    };
    attended(work, client, frames, &backlog, cancel)
        .await
        .flatten()
}

/// An MCP call's result as its reply line: raw JSON framing
/// `{"mcp":{"isError":<bool>,"raw":<json>}}` under `OutputMcpResult::Json` (no
/// string double-escaping across the socket), `{"mcp":{"text","isError"}}`
/// under `OutputMcpResult::Text` and `OutputMcpResult::Yaml`, or `{"mcpError":{"code","message"}}` for
/// protocol errors (cancelled, closing).
fn mcp_reply(result: Result<McpResult, RuntimeError>, format: OutputMcpResult) -> ReplyFrame {
    match result {
        Ok(McpResult { text, is_error }) => {
            if format == OutputMcpResult::Json && !text.contains(['\n', '\r']) {
                let mut raw = Vec::with_capacity(text.len() + 36);
                raw.extend_from_slice(b"{\"");
                raw.extend_from_slice(MCP.as_bytes());
                raw.extend_from_slice(if is_error {
                    b"\":{\"isError\":true,\"raw\":"
                } else {
                    b"\":{\"isError\":false,\"raw\":"
                });
                raw.extend_from_slice(text.as_bytes());
                raw.extend_from_slice(b"}}\n");
                ReplyFrame::RawLine(raw)
            } else {
                ReplyFrame::Json(json!({ MCP: { "text": text, "isError": is_error } }))
            }
        }
        Err(error) => {
            ReplyFrame::Json(json!({ MCP_ERROR: { "code": error.code, "message": error.message } }))
        }
    }
}

/// The runtime lease, surface and ask of `request`, or why this server does not
/// run it.
async fn served(
    daemon: &Daemon,
    request: &mut Value,
) -> Result<(RuntimeLease, Surface, Asked), String> {
    let (Some(surface), Some(cwd), Some(identity), Ok(env)) = (
        request["surface"].as_str().and_then(Surface::parse),
        request["cwd"].as_str().map(PathBuf::from),
        request["identity"].as_str().map(str::to_owned),
        serde_json::from_value::<BTreeMap<String, String>>(request["env"].take()),
    ) else {
        return Err("the request was not one this server reads".into());
    };
    let asked = if request[PREWARM] == true {
        if surface != Surface::Mcp {
            return Err("only an MCP session asks to prewarm".into());
        }
        Asked::Prewarm
    } else {
        let (Some(tool), Some(json_out)) = (
            request["tool"].as_str().map(str::to_owned),
            request["json"].as_bool(),
        ) else {
            return Err("the request was not one this server reads".into());
        };
        if !ToolId::from_name(&tool).is_some_and(runs_on_server) {
            return Err(format!("it does not run {tool}"));
        }
        Asked::Tool {
            tool,
            json_out,
            input: request["input"].take(),
        }
    };
    if request["process"].as_str() != Some(own_process_identity().as_str()) {
        return Err("it runs under another process environment or sandbox than this call".into());
    }
    let served = daemon.runtime_for(surface, &cwd, env, &identity).await?;
    Ok((served, surface, asked))
}
