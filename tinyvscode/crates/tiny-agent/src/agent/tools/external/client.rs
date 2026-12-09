//! Keep a single stdio transport per external server for the lifetime of a turn.
use super::{ExternalMcpServer, Result, State};
use crate::{
    direct::{MAX_RESPONSE_BYTES, workspace_tools::ensure_active},
    rpc,
};
use anyhow::{Context, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    time::{Duration, Instant},
};

struct Work {
    frame: Value,
    answer: SyncSender<Result<Value>>,
}

pub(super) struct Client {
    child: Child,
    work: SyncSender<Work>,
    next: u64,
    pub(super) modern: bool,
    pub(super) http: bool,
    pub(super) spec: ExternalMcpServer,
    pub(super) cwd: std::path::PathBuf,
}

impl Drop for Client {
    fn drop(&mut self) {
        crate::proc_group::kill_group(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Client {
    pub fn start(spec: &ExternalMcpServer, cwd: &Path) -> Result<Self> {
        let mut command = Command::new(&spec.command);
        crate::proc_group::own_group(&mut command);
        crate::child_env::baseline(&mut command);
        command
            .args(&spec.args)
            .envs(spec.env.iter().map(|(k, v)| (k, v)))
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command
            .spawn()
            .context("Could not start approved MCP wrapper")?;
        let input = Arc::new(Mutex::new(child.stdin.take().expect("piped MCP input")));
        let mut output = BufReader::new(child.stdout.take().expect("piped MCP output"));
        let (tx, rx) = mpsc::sync_channel::<Work>(1);
        let client = Self {
            child,
            work: tx,
            next: 0,
            modern: false,
            http: false,
            spec: spec.clone(),
            cwd: cwd.to_owned(),
        };
        let (replies, received) = mpsc::sync_channel(1);
        let limit = Arc::new(AtomicUsize::new(MAX_RESPONSE_BYTES));
        let peer_input = Arc::clone(&input);
        let read_limit = Arc::clone(&limit);
        std::thread::Builder::new()
            .name("tiny-mcp-input".into())
            .spawn(move || {
                loop {
                    let response = read_reply(&mut output, &peer_input, &read_limit);
                    let failed = response.is_err();
                    if replies.send(response).is_err() || failed {
                        break;
                    }
                }
            })?;
        std::thread::Builder::new()
            .name("tiny-mcp-peer".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    let result = (|| -> Result<Value> {
                        let bytes = if job.frame["method"] == "resources/read" {
                            crate::mcp::version::SKILL_RESOURCE_FRAME_BYTES
                        } else {
                            MAX_RESPONSE_BYTES
                        };
                        limit.store(bytes, Ordering::Release);
                        write_frame(&input, &job.frame).context("Could not send MCP request")?;
                        if job.frame.get("id").is_none() {
                            return Ok(Value::Null);
                        }
                        let response = received.recv().context("MCP disconnected")??;
                        ensure!(
                            response["id"] == job.frame["id"],
                            "Unexpected MCP response ID"
                        );
                        Ok(response)
                    })();
                    let failed = result.is_err();
                    if job.answer.send(result).is_err() || failed {
                        break;
                    }
                }
            })?;
        Ok(client)
    }

    fn send(&self, frame: Value, state: &Mutex<State>, deadline: Option<Instant>) -> Result<Value> {
        let (answer, rx) = mpsc::sync_channel(1);
        ensure_active(state)?;
        self.work
            .send(Work { frame, answer })
            .map_err(|_| anyhow::anyhow!("MCP disconnected"))?;
        loop {
            if let Err(err) = ensure_active(state) {
                crate::proc_group::kill_group(self.child.id());
                return Err(err);
            }
            if deadline.is_some_and(|until| Instant::now() >= until) {
                crate::proc_group::kill_group(self.child.id());
                return Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into());
            }
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(reply) => return reply,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    bail!("MCP disconnected; tool outcome may be unknown")
                }
            }
        }
    }
    pub fn request(&mut self, method: &str, params: Value, state: &Mutex<State>) -> Result<Value> {
        let response = self.raw_request(method, params, state, None)?;
        if let Some(status) = super::negotiation::http_status(&response) {
            bail!("MCP server returned HTTP {status}");
        }
        let result = response
            .get("result")
            .context("MCP server refused the operation")?;
        if self.modern {
            ensure!(
                result
                    .get("resultType")
                    .is_none_or(|kind| kind == "complete"),
                "MCP server returned an unsupported result type"
            );
        }
        Ok(result.clone())
    }

    pub(super) fn raw_request(
        &mut self,
        method: &str,
        mut params: Value,
        state: &Mutex<State>,
        deadline: Option<Instant>,
    ) -> Result<Value> {
        self.next += 1;
        if self.modern {
            params["_meta"] = super::negotiation::metadata();
        }
        self.send(
            json!({"jsonrpc":"2.0","id":self.next,"method":method,"params":params}),
            state,
            deadline,
        )
    }

    pub fn notify(&self, method: &str, state: &Mutex<State>) -> Result<()> {
        self.send(json!({"jsonrpc":"2.0","method":method}), state, None)?;
        Ok(())
    }
}

fn write_frame(input: &Mutex<impl Write>, frame: &Value) -> Result<()> {
    let mut input = input
        .lock()
        .map_err(|_| anyhow::anyhow!("MCP input unavailable"))?;
    Ok(rpc::write_message(&mut *input, frame)?)
}

/// Read continuously, including while the model is thinking between MCP operations.
fn read_reply(
    output: &mut impl BufRead,
    input: &Mutex<impl Write>,
    limit: &AtomicUsize,
) -> Result<Value> {
    loop {
        // A request can change the permitted response size while stdout is idle.
        ensure!(!output.fill_buf()?.is_empty(), "MCP disconnected");
        let bytes = limit.load(Ordering::Acquire);
        let mut buf = Vec::new();
        let n = output
            .by_ref()
            .take((bytes + 1) as u64)
            .read_until(b'\n', &mut buf)?;
        ensure!(
            n > 0 && n <= bytes,
            "MCP response missing or exceeds its byte limit"
        );
        let response: Value =
            serde_json::from_slice(&buf).map_err(|_| anyhow::anyhow!("Invalid MCP response"))?;
        ensure!(
            response["jsonrpc"] == "2.0",
            "Invalid MCP protocol envelope"
        );
        if response.get("method").is_some() {
            if response.get("id").is_some() {
                let reply = if response["method"] == "ping" {
                    rpc::response(response["id"].clone(), json!({}))
                } else {
                    rpc::error_response(
                        response["id"].clone(),
                        &rpc::RpcError::new(rpc::METHOD_NOT_FOUND, "Client method unavailable"),
                    )
                };
                write_frame(input, &reply)?;
            }
            continue;
        }
        limit.store(MAX_RESPONSE_BYTES, Ordering::Release);
        ensure!(
            response.get("result").is_some() != response.get("error").is_some(),
            "Malformed MCP response"
        );
        return Ok(response);
    }
}
