//! Starting and stopping a server, and the request plumbing every feature uses.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use super::reader::{Answer, Live, Pending, STOPPED, Waiter, end, read_loop};
use super::transport::{Outbox, Queue, write_loop};
use super::{
    OnDiagnostics, OnExit, RequestId, SHUTDOWN_GRACE, START_TIMEOUT, Server, split_command, uri,
};
use crate::features::{self, Capabilities};
use crate::process;

impl Server {
    /// Starts the server given as a command line (the program and its arguments, split as
    /// [`split_command`] does) for the folder `root`, and waits for it to say it is ready.
    pub fn start(command_line: &str, root: &Path, on_diagnostics: OnDiagnostics) -> Result<Self> {
        Self::start_roots(command_line, root, &[], on_diagnostics)
    }

    /// Starts the server for `root` while advertising all trusted `workspace_folders`
    /// (`(folder_path, display_name)`) in `initialize.workspaceFolders`.
    pub fn start_roots(
        command_line: &str,
        root: &Path,
        workspace_folders: &[(PathBuf, String)],
        on_diagnostics: OnDiagnostics,
    ) -> Result<Self> {
        let words = split_command(command_line)?;
        let (program, args) = words
            .split_first()
            .context("the language server command is empty")?;
        let mut command = Command::new(program);
        command
            .args(args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = process::own_group(&mut command)
            .spawn()
            .with_context(|| format!("could not start the language server `{program}`"))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            process::stop(&mut child);
            bail!("the language server's input and output were not piped");
        };
        let pending: Pending = Arc::new(Mutex::new(Some(Live::default())));
        let (outbox, queue) = Outbox::new();
        let threads = spawn_threads(stdin, stdout, &pending, &outbox, queue, on_diagnostics);
        let mut server = Self {
            child: Some(child),
            outbox,
            pending,
            next_id: 0,
            documents: HashMap::new(),
            closed_versions: HashMap::new(),
            capabilities: Capabilities::default(),
        };
        // Dropping the server stops the process.
        threads.context("could not start the language server's reader and writer")?;
        let root_uri = uri(root);
        let name = root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let folders_json: Vec<Value> = if workspace_folders.is_empty() {
            vec![json!({ "uri": root_uri, "name": name })]
        } else {
            workspace_folders
                .iter()
                .map(|(p, n)| json!({ "uri": uri(p), "name": n }))
                .collect()
        };
        let formats = json!(["markdown", "plaintext"]);
        let ready = server.request_within(
            "initialize",
            json!({
                "processId": std::process::id(),
                "rootUri": root_uri,
                "workspaceFolders": folders_json,
                "capabilities": {
                    "workspace": {
                        "workspaceFolders": true,
                        "workspaceEdit": { "documentChanges": true }
                    },
                    "textDocument": {
                        "publishDiagnostics": {},
                        "definition": {},
                        "references": {},
                        "rename": { "prepareSupport": true },
                        "codeAction": {},
                        "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
                        "synchronization": { "didSave": true },
                        "hover": { "contentFormat": formats },
                        "completion": {
                            "completionItem": {
                                // The editor has no tab stops; snippets a server sends
                                // anyway are reduced to plain text.
                                "snippetSupport": false,
                                "documentationFormat": formats,
                                "resolveSupport": {
                                    "properties": ["documentation", "detail", "additionalTextEdits"]
                                }
                            },
                            "contextSupport": true
                        },
                        "signatureHelp": {
                            "signatureInformation": {
                                "documentationFormat": formats,
                                "parameterInformation": { "labelOffsetSupport": true },
                                "activeParameterSupport": true
                            },
                            "contextSupport": true
                        }
                    }
                }
            }),
            START_TIMEOUT,
        );
        match ready {
            Ok(answer) => server.capabilities = features::capabilities_of(&answer),
            // Dropping the server stops the process.
            Err(err) => {
                return Err(err.context(format!("the language server `{program}` did not start")));
            }
        }
        server.notify("initialized", json!({}))?;
        Ok(server)
    }
    /// What the server said it supports.
    pub fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    /// Process identifier of the running language server, while alive.
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }
    /// Queues a notification; it never waits for the server's input.
    pub(super) fn notify(&self, method: &str, params: Value) -> Result<()> {
        let mut message = json!({ "jsonrpc": "2.0", "method": method });
        message["params"] = params;
        self.outbox.send(&message)
    }

    /// Runs `callback` once when the connection to the server ends: its output ended or
    /// could not be read (it exited, crashed or broke the framing), or its input could not
    /// be written. It runs on the reader or writer thread, after every request still waiting
    /// has been told; at once on this thread when the connection has already ended.
    /// Dropping the server ends the connection too, so a callback registered before the drop
    /// runs then. A server process that exits while a process it started keeps its output
    /// open is noticed by [`Server::has_exited`], not here.
    pub fn on_exit(&self, callback: OnExit) {
        let callback = match self.pending.lock().as_deref_mut() {
            Ok(Some(live)) => {
                live.exits.push(callback);
                return;
            }
            _ => callback,
        };
        callback();
    }

    /// Sends a request and waits for its answer. The request is only queued, so `within`
    /// counts from the moment it is asked, whether or not the server reads its input; when
    /// it passes first, the request is cancelled ([`Server::cancel`]), so its waiter does
    /// not stay behind.
    pub(super) fn request_within(
        &mut self,
        method: &str,
        params: Value,
        within: Duration,
    ) -> Result<Value> {
        let (answer, waiting) = channel();
        let id = self.send_request(method, params, Waiter::Channel(answer))?;
        match waiting.recv_timeout(within) {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(message)) => bail!("{message}"),
            Err(RecvTimeoutError::Disconnected) => bail!("{STOPPED}"),
            Err(RecvTimeoutError::Timeout) => {
                // The server may still be alive; a failed notice changes nothing here.
                let _ = self.cancel(RequestId(id));
                bail!("the language server did not answer `{method}`")
            }
        }
    }

    /// Sends a request whose answer the reader thread hands to `on`. When sending fails,
    /// `on` is dropped without being called.
    pub(super) fn call(
        &mut self,
        method: &str,
        params: Value,
        on: impl FnOnce(Answer) + Send + 'static,
    ) -> Result<RequestId> {
        self.send_request(method, params, Waiter::Callback(Box::new(on)))
            .map(RequestId)
    }

    pub(super) fn send_request(
        &mut self,
        method: &str,
        params: Value,
        waiter: Waiter,
    ) -> Result<u64> {
        self.next_id += 1;
        let id = self.next_id;
        self.pending
            .lock()
            .ok()
            .as_deref_mut()
            .and_then(Option::as_mut)
            .ok_or_else(|| anyhow!("{STOPPED}"))?
            .requests
            .insert(id, waiter);
        let mut message = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        message["params"] = params;
        let sent = self.outbox.send(&message);
        if let Err(err) = sent {
            let waiter = self
                .pending
                .lock()
                .ok()
                .and_then(|mut pending| pending.as_mut()?.requests.remove(&id));
            // Dropped outside the lock.
            drop(waiter);
            return Err(err);
        }
        Ok(id)
    }
    /// Stops waiting for a request: its callback is dropped and never called, and the server
    /// is told it may stop working on it (`$/cancelRequest`). An answer already given or
    /// being delivered is not taken back; nothing happens for an id no longer waiting.
    pub fn cancel(&mut self, id: RequestId) -> Result<()> {
        let waiting = self
            .pending
            .lock()
            .ok()
            .and_then(|mut pending| pending.as_mut()?.requests.remove(&id.0));
        if waiting.is_none() {
            return Ok(());
        }
        // Dropped here, outside the lock.
        drop(waiting);
        self.notify("$/cancelRequest", json!({ "id": id.0 }))
    }
    /// Whether the server has ended: its process exited, or its output ended or can no
    /// longer be read (then requests fail at once and dropping the server stops it).
    pub fn has_exited(&mut self) -> bool {
        let reading = self.pending.lock().is_ok_and(|pending| pending.is_some());
        !reading
            || self
                .child
                .as_mut()
                .is_none_or(|child| !matches!(child.try_wait(), Ok(None)))
    }
}

/// Starts the writer and reader threads. When the writer cannot write, the connection ends
/// as when the output ends.
fn spawn_threads(
    stdin: std::process::ChildStdin,
    stdout: std::process::ChildStdout,
    pending: &Pending,
    outbox: &Outbox,
    queue: Queue,
    on_diagnostics: OnDiagnostics,
) -> std::io::Result<()> {
    let writer_pending = Arc::clone(pending);
    std::thread::Builder::new()
        .name("lsp-writer".to_owned())
        .spawn(move || {
            write_loop(stdin, queue, || end(&writer_pending));
        })?;
    let (pending, replies) = (Arc::clone(pending), outbox.clone());
    std::thread::Builder::new()
        .name("lsp-reader".to_owned())
        .spawn(move || read_loop(stdout, &replies, &pending, &on_diagnostics))?;
    Ok(())
}

impl Drop for Server {
    /// Never waits: the polite `shutdown` and `exit` are queued (when the process still
    /// runs), and [`retire`] stops the process on a thread of its own.
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let alive = matches!(child.try_wait(), Ok(None));
        let (ended_tx, ended) = channel();
        self.on_exit(Box::new(move || {
            let _ = ended_tx.send(());
        }));
        if alive {
            self.next_id += 1;
            let _ = self.outbox.send(&json!({
                "jsonrpc": "2.0", "id": self.next_id, "method": "shutdown", "params": null
            }));
            let _ = self
                .outbox
                .send(&json!({ "jsonrpc": "2.0", "method": "exit", "params": null }));
        }
        retire(
            child,
            ended,
            if alive {
                SHUTDOWN_GRACE
            } else {
                Duration::ZERO
            },
        );
    }
}

/// Hands a dropped server's process to a thread of its own, which waits up to `grace` for
/// the connection to end (the server read `exit` and closed its output), then stops its
/// whole process group so helper children (`tsserver`, `cargo check`, …) never outlive it,
/// and reaps it. Without a thread the process is stopped here, without the grace.
fn retire(child: Child, ended: Receiver<()>, grace: Duration) {
    let (hand_over, handed) = channel::<Child>();
    let retirer = std::thread::Builder::new()
        .name("lsp-retire".to_owned())
        .spawn(move || {
            if let Ok(mut child) = handed.recv() {
                let _ = ended.recv_timeout(grace);
                process::stop(&mut child);
            }
        });
    let mut left = match retirer {
        Ok(_) => match hand_over.send(child) {
            Ok(()) => return,
            Err(unsent) => unsent.0,
        },
        Err(_) => child,
    };
    process::stop(&mut left);
}
