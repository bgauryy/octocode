//! External DAP process, sharing bounded Content-Length framing with LSP.
//! Process creation, reads, writes and cleanup run off the caller's thread.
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
        let words = crate::split_command(command)?;
        if words.first().is_none_or(String::is_empty) {
            bail!("Empty debug adapter command");
        }
        let (outbox, queue) = Outbox::new();
        let (stop, stopped) = mpsc::channel();
        let (events, receiver) = mpsc::sync_channel(64);
        let reader_stop = stop.clone();
        std::thread::spawn(move || {
            let mut command = Command::new(&words[0]);
            command
                .args(&words[1..])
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
            let _ = stopped.recv();
            crate::process::stop(&mut child);
        });
        Ok(Self {
            outbox,
            stop,
            events: receiver,
            sequence: 0,
        })
    }

    pub fn request(&mut self, command: &str, arguments: &Value) -> Result<u64> {
        self.sequence += 1;
        self.outbox.send(
            &json!({"seq":self.sequence,"type":"request","command":command,"arguments":arguments}),
        )?;
        Ok(self.sequence)
    }

    /// Reverse requests (for example runInTerminal) must receive an explicit refusal.
    pub fn reject(&mut self, request: &Value) -> Result<()> {
        self.sequence += 1;
        self.outbox.send(&json!({"seq": self.sequence, "type":"response", "request_seq":request["seq"],
            "command":request["command"], "success":false, "message":"Reverse requests are not supported"}))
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restricted_adapter_cannot_start() {
        assert!(Session::start("does-not-exist", PathBuf::new(), false, Arc::new(|| {})).is_err());
    }
}
