//! Keep reading cancellation while an HTTP call is awaiting its response.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{self, BufRead, Write};
use std::process::Child;
use std::sync::{Arc, Mutex, mpsc};

use super::{LIMIT, Session, encode_replies};

enum Event {
    Input(String),
    End(io::Result<()>),
    Complete(Session, Result<Vec<Vec<u8>>>),
}

#[derive(Default)]
struct ProcessState {
    cancelled: bool,
    child: Option<Child>,
}

#[derive(Default)]
pub(super) struct Process(Mutex<ProcessState>);

impl Process {
    pub fn spawn(
        &self,
        cmd: &mut std::process::Command,
    ) -> Result<(std::process::ChildStdin, std::process::ChildStdout)> {
        let mut state = self.0.lock().expect("MCP request mutex");
        ensure!(!state.cancelled, "MCP request cancelled");
        let mut child = cmd.spawn().context("Cannot start system curl for MCP")?;
        let stdin = child.stdin.take().expect("piped MCP request");
        let stdout = child.stdout.take().expect("piped MCP response");
        state.child = Some(child);
        Ok((stdin, stdout))
    }

    pub fn finish(&self, result: Result<String>) -> Result<String> {
        let mut child = self
            .0
            .lock()
            .expect("MCP request mutex")
            .child
            .take()
            .context("MCP request has no process")?;
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait()?;
        ensure!(result.is_err() || status.success(), "MCP connection failed");
        result
    }

    fn cancel(&self) {
        let mut state = self.0.lock().expect("MCP request mutex");
        state.cancelled = true;
        if let Some(child) = state.child.as_mut() {
            let _ = child.kill();
        }
    }

    fn cancelled(&self) -> bool {
        self.0.lock().expect("MCP request mutex").cancelled
    }
}

struct Flight {
    request_id: Option<Value>,
    process: Arc<Process>,
}

impl Drop for Flight {
    fn drop(&mut self) {
        self.process.cancel();
    }
}

#[derive(Default)]
struct Pending {
    messages: VecDeque<(Value, usize)>,
    bytes: usize,
}

impl Pending {
    fn input(&mut self, active: Option<&Flight>, line: &str) -> Result<()> {
        let message: Value = serde_json::from_str(line).context("Invalid MCP request")?;
        if let Some(request_id) = crate::mcp::cancel_request_id(line) {
            let matches = |id: &Value| {
                request_id
                    .as_ref()
                    .is_none_or(|target| crate::mcp::request_ids_match(id, target))
            };
            if let Some(active) = active
                && active.request_id.as_ref().is_some_and(matches)
            {
                active.process.cancel();
            }
            self.messages.retain(|(message, size)| {
                let keep = message.get("id").is_none_or(|id| !matches(id));
                if !keep {
                    self.bytes -= size;
                }
                keep
            });
            self.push(message, line.len(), true)
        } else {
            self.push(message, line.len(), false)
        }
    }

    fn push(&mut self, value: Value, bytes: usize, urgent: bool) -> Result<()> {
        ensure!(
            self.bytes + bytes <= LIMIT,
            "Pending MCP requests exceed the transport limit"
        );
        self.bytes += bytes;
        if urgent {
            self.messages.push_front((value, bytes));
        } else {
            self.messages.push_back((value, bytes));
        }
        Ok(())
    }

    fn pop(&mut self) -> Option<Value> {
        let (value, bytes) = self.messages.pop_front()?;
        self.bytes -= bytes;
        Some(value)
    }
}

pub(super) fn run(
    url: &str,
    secret: impl Fn() -> Result<Option<String>>,
    stdin: impl BufRead + Send + 'static,
    mut stdout: impl Write,
    disconnect_cancels: bool,
) -> Result<()> {
    let (tx, rx) = mpsc::sync_channel(1);
    let input_tx = tx.clone();
    std::thread::Builder::new()
        .name("mcp-http-input".into())
        .spawn(move || {
            read_input(stdin, &input_tx);
        })?;

    let mut session = Some(Session::default());
    let mut flight: Option<Flight> = None;
    let mut pending = Pending::default();
    let mut closed = false;
    loop {
        if flight.is_none() {
            if let Some(message) = pending.pop() {
                flight = Some(post(
                    session.take().expect("MCP session is available"),
                    message,
                    url,
                    secret()?,
                    tx.clone(),
                )?);
            } else if closed {
                return Ok(());
            }
        }
        match rx.recv().context("MCP transport disconnected")? {
            Event::Input(line) => pending.input(flight.as_ref(), &line)?,
            Event::End(status) => {
                status?;
                if disconnect_cancels {
                    return Ok(());
                }
                closed = true;
            }
            Event::Complete(next, reply) => {
                let finished = flight.take().expect("MCP request is active");
                session = Some(next);
                if !finished.process.cancelled() {
                    for bytes in reply? {
                        stdout.write_all(&bytes)?;
                    }
                    stdout.flush()?;
                }
            }
        }
    }
}

fn read_input(mut stdin: impl BufRead, tx: &mpsc::SyncSender<Event>) {
    let result = loop {
        match crate::rpc::read_line(&mut stdin) {
            Ok(Some(line)) => {
                if tx.send(Event::Input(line)).is_err() {
                    return;
                }
            }
            Ok(None) => break Ok(()),
            Err(error) => break Err(error),
        }
    };
    let _ = tx.send(Event::End(result));
}

fn post(
    mut session: Session,
    message: Value,
    url: &str,
    secret: Option<String>,
    tx: mpsc::SyncSender<Event>,
) -> Result<Flight> {
    let url = url.to_owned();
    let request_id = message.get("id").cloned();
    let process = Arc::new(Process::default());
    let request = process.clone();
    std::thread::Builder::new()
        .name("mcp-http-request".into())
        .spawn(move || {
            let reply = session
                .post(&url, secret.as_deref(), &message, &request)
                .and_then(|reply| encode_replies(reply, secret.as_deref()));
            let _ = tx.send(Event::Complete(session, reply));
        })?;
    Ok(Flight {
        request_id,
        process,
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufReader, Read as _};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::time::Duration;

    fn read_post(listener: &TcpListener) -> (TcpStream, Value) {
        let (stream, _) = listener.accept().expect("accept fixture request");
        let mut reader = BufReader::new(stream);
        let mut length = 0;
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).expect("read fixture header") > 0);
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
                length = value.trim().parse().expect("parse fixture request length");
            }
        }
        let mut request = vec![0; length];
        reader
            .read_exact(&mut request)
            .expect("read fixture request");
        (
            reader.into_inner(),
            serde_json::from_slice(&request).expect("decode fixture request"),
        )
    }

    #[test]
    fn cancellation_interrupts_http_and_keeps_the_bridge_usable() {
        let provider = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", provider.local_addr().unwrap());
        let (started, awaiting) = mpsc::channel();
        let fixture = std::thread::spawn(move || {
            let (slow, request) = read_post(&provider);
            assert_eq!(request["id"], 11);
            started.send(()).unwrap();

            let (mut cancel, request) = read_post(&provider);
            assert_eq!(request["method"], "notifications/cancelled");
            cancel
                .write_all(
                    b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();

            let (mut normal, request) = read_post(&provider);
            assert_eq!(request["id"], 12);
            let body = r#"{"jsonrpc":"2.0","id":12,"result":{}}"#;
            write!(normal, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            drop(slow);
        });
        let local = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(local.local_addr().unwrap()).unwrap();
        let (bridge, _) = local.accept().unwrap();
        let worker = std::thread::spawn(move || {
            run(
                &url,
                || Ok(None),
                BufReader::new(bridge.try_clone().unwrap()),
                bridge,
                true,
            )
        });
        crate::rpc::write_message(
            &mut client,
            &serde_json::json!({"jsonrpc":"2.0","id":11,"method":"ping"}),
        )
        .unwrap();
        awaiting.recv_timeout(Duration::from_secs(5)).unwrap();
        crate::rpc::write_message(
            &mut client,
            &serde_json::json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":11}}),
        )
        .unwrap();
        crate::rpc::write_message(
            &mut client,
            &serde_json::json!({"jsonrpc":"2.0","id":12,"method":"ping"}),
        )
        .unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let message = crate::rpc::read_line(&mut BufReader::new(&client))
            .unwrap()
            .unwrap();
        assert_eq!(serde_json::from_str::<Value>(&message).unwrap()["id"], 12);
        client.shutdown(Shutdown::Both).unwrap();
        worker.join().unwrap().unwrap();
        fixture.join().unwrap();
    }
}
