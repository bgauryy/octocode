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
        Mutex,
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    time::Duration,
};

struct Work {
    frame: Value,
    answer: SyncSender<Result<Value>>,
}

pub(super) struct Client {
    child: Child,
    work: SyncSender<Work>,
    next: u64,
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
        let mut input = child.stdin.take().expect("piped MCP input");
        let mut output = BufReader::new(child.stdout.take().expect("piped MCP output"));
        let (tx, rx) = mpsc::sync_channel::<Work>(1);
        let client = Self {
            child,
            work: tx,
            next: 0,
        };
        std::thread::Builder::new()
            .name("tiny-mcp-peer".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    let result = exchange(&mut input, &mut output, &job.frame);
                    let failed = result.is_err();
                    if job.answer.send(result).is_err() || failed {
                        break;
                    }
                }
            })?;
        Ok(client)
    }

    fn send(&self, frame: Value, state: &Mutex<State>) -> Result<Value> {
        let (answer, rx) = mpsc::sync_channel(1);
        ensure_active(state)?;
        self.work
            .send(Work { frame, answer })
            .map_err(|_| anyhow::anyhow!("MCP disconnected"))?;
        loop {
            ensure_active(state)?;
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
        self.next += 1;
        let mut frame = json!({"jsonrpc":"2.0","id":self.next,"method":method});
        frame["params"] = params;
        self.send(frame, state)
    }
    pub fn notify(&self, method: &str, state: &Mutex<State>) -> Result<()> {
        self.send(json!({"jsonrpc":"2.0","method":method}), state)?;
        Ok(())
    }
}

fn exchange(input: &mut impl Write, output: &mut impl BufRead, frame: &Value) -> Result<Value> {
    rpc::write_message(input, frame).context("Could not send MCP request")?;
    if frame.get("id").is_none() {
        return Ok(Value::Null);
    }
    loop {
        let mut buf = Vec::new();
        let n = output
            .by_ref()
            .take((MAX_RESPONSE_BYTES + 1) as u64)
            .read_until(b'\n', &mut buf)?;
        ensure!(
            n > 0 && n <= MAX_RESPONSE_BYTES,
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
                rpc::write_message(
                    input,
                    &json!({"jsonrpc":"2.0","id":response["id"],"error":{"code":-32601,"message":"Client method unavailable"}}),
                )?;
            }
            continue;
        }
        ensure!(response["id"] == frame["id"], "Unexpected MCP response ID");
        return response
            .get("result")
            .cloned()
            .context("MCP server refused the operation");
    }
}
