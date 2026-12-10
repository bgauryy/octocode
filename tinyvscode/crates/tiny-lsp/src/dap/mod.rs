//! External DAP process, sharing bounded Content-Length framing with LSP.
//! Process creation, reads, writes and cleanup run off the caller's thread.
pub mod controller;
mod javascript;
pub mod packages;
mod tcp;
use crate::client::transport::{self, Frame, Outbox};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::io::BufReader;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, mpsc};

pub struct Session {
    outbox: Outbox,
    stop: mpsc::Sender<()>,
    events: mpsc::Receiver<Result<Value, String>>,
    sequence: u64,
    endpoint: Arc<std::sync::Mutex<Option<std::net::SocketAddr>>>,
}

impl Session {
    /// Refuses untrusted workspaces before spawning any thread or process.
    pub fn start(
        command: &str,
        root: PathBuf,
        trusted: bool,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self> {
        if !trusted {
            bail!("Debug adapters are disabled in restricted folders");
        }
        if command == "javascript" {
            return Self::javascript(root, wake);
        }
        if let Some(address) = command.strip_prefix("tcp://") {
            return Self::connect(address, trusted, wake);
        }
        let package = command.strip_prefix("package:").map(str::to_owned);
        let words = if package.is_some() {
            vec![String::new()]
        } else if command == "codelldb" {
            vec![
                packages::codelldb_command(&packages::home()?)?
                    .to_string_lossy()
                    .into_owned(),
            ]
        } else {
            crate::split_command(command)?
        };
        if package.is_none() && words.first().is_none_or(String::is_empty) {
            bail!("Empty debug adapter command");
        }
        let (outbox, queue) = Outbox::new();
        let (stop, stopped) = mpsc::channel();
        let (events, receiver) = mpsc::sync_channel(64);
        let reader_stop = stop.clone();
        std::thread::spawn(move || {
            let installed = if let Some(name) = package {
                match packages::installed(&name) {
                    Ok(installed) => installed,
                    Err(error) => {
                        let _ = events.send(Err(format!("{error:#}")));
                        wake();
                        return;
                    }
                }
            } else {
                crate::install::InstalledCommand {
                    program: words[0].clone().into(),
                    args: words[1..].to_vec(),
                    env: Vec::new(),
                }
            };
            let mut command = Command::new(&installed.program);
            command
                .args(&installed.args)
                .envs(installed.env)
                .current_dir(root)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            let mut child = match crate::process::own_group(&mut command).spawn() {
                Ok(child) => child,
                Err(error) => {
                    let _ = events.send(Err(error.to_string()));
                    wake();
                    return;
                }
            };
            let input = child.stdin.take().expect("piped adapter input");
            let output = child.stdout.take().expect("piped adapter output");
            let writer_stop = reader_stop.clone();
            std::thread::spawn(move || {
                transport::write_loop(input, queue, || {
                    let _ = writer_stop.send(());
                });
            });
            read_events(output, events, wake, reader_stop);
            let _ = stopped.recv();
            crate::process::stop(&mut child);
        });
        Ok(Self {
            outbox,
            stop,
            events: receiver,
            sequence: 0,
            endpoint: Arc::default(),
        })
    }

    pub fn request(&mut self, command: &str, arguments: &Value) -> Result<u64> {
        self.sequence += 1;
        self.outbox.send(
            &json!({"seq":self.sequence,"type":"request","command":command,"arguments":arguments}),
        )?;
        Ok(self.sequence)
    }

    pub fn endpoint(&self) -> Option<std::net::SocketAddr> {
        self.endpoint.lock().ok().and_then(|value| *value)
    }
    pub fn respond(&mut self, request: &Value, error: Option<&str>) -> Result<()> {
        self.sequence += 1;
        self.outbox.send(
            &json!({"seq": self.sequence, "type":"response", "request_seq":request["seq"],
            "command":request["command"], "success":error.is_none(), "message":error}),
        )
    }
    pub fn reject(&mut self, request: &Value) -> Result<()> {
        self.respond(request, Some("Reverse request is not supported"))
    }

    pub fn poll(&self) -> Option<Result<Value, String>> {
        self.events.try_recv().ok()
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

fn read_events(
    output: impl std::io::Read + Send + 'static,
    events: mpsc::SyncSender<Result<Value, String>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    reader_stop: mpsc::Sender<()>,
) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(output);
        loop {
            match transport::read_frame(&mut reader, transport::MAX_MESSAGE_BYTES) {
                Frame::Message(value) => {
                    if events.send(Ok(value)).is_err() {
                        break;
                    }
                    wake();
                }
                Frame::Skipped => {
                    let _ = events.send(Err("Invalid or oversized adapter message".into()));
                    wake();
                }
                Frame::End => {
                    let _ = events.send(Err("Debug adapter exited".into()));
                    wake();
                    break;
                }
            }
        }
        let _ = reader_stop.send(());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restricted_adapter_cannot_start() {
        assert!(Session::start("does-not-exist", PathBuf::new(), false, Arc::new(|| {})).is_err());
    }
}
