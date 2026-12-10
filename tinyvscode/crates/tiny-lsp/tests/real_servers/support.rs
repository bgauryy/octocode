//! Starting a real server through `tee`, waiting for answers, and keeping the traffic.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::Value;
use tiny_lsp::{
    Diagnostic, OnDiagnostics, REQUEST_TIMEOUT, RequestId, Server, join_command, quote_word,
};

/// The longest a server gets to become ready (index the project and its standard library).
pub(crate) const READY_WITHIN: Duration = Duration::from_mins(4);
/// The pause between two attempts while a server is not ready.
pub(crate) const RETRY_EVERY: Duration = Duration::from_millis(250);

/// The folder raw answers go to, and scratch projects are made in.
pub(crate) fn base() -> PathBuf {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode");
    let base = if repo.is_dir() {
        repo.join("tmp/te-lsp-real")
    } else {
        std::env::temp_dir().join("te-lsp-real")
    };
    std::fs::create_dir_all(&base).unwrap();
    base.canonicalize().unwrap()
}

/// The server's program, or `None` (with a note) when it is not installed.
pub(crate) fn installed(candidates: &[PathBuf], name: &str) -> Option<PathBuf> {
    let found = candidates
        .iter()
        .find(|path| path.is_file())
        .cloned()
        .or_else(|| {
            let path = std::env::var_os("PATH");
            let home = home();
            tiny_lsp::which(
                name,
                &tiny_lsp::detect::search_path(path.as_deref(), Some(&home)),
            )
        });
    if found.is_none() {
        eprintln!(
            "skipped: {name} was not found in candidates, PATH or user tool directories ({candidates:?})"
        );
    }
    found
}

pub(crate) fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

/// The character index of `needle`'s first occurrence plus `offset` characters.
pub(crate) fn index_of(text: &str, needle: &str, offset: usize) -> usize {
    let byte = text
        .find(needle)
        .unwrap_or_else(|| panic!("{needle:?} not in the text"));
    text[..byte].chars().count() + offset
}

/// Sends a request whose answer a callback puts on a channel, and waits for it.
pub(crate) fn answer<T: Send + 'static>(
    ask: impl FnOnce(Sender<T>) -> anyhow::Result<RequestId>,
) -> Option<T> {
    let (sent, answer) = channel();
    ask(sent).ok()?;
    answer.recv_timeout(REQUEST_TIMEOUT).ok()
}

/// Asks again until `ask` gives something, within [`READY_WITHIN`]; returns it and how long
/// it took.
pub(crate) fn until<T>(what: &str, mut ask: impl FnMut() -> Option<T>) -> (T, Duration) {
    let started = Instant::now();
    loop {
        if let Some(found) = ask() {
            return (found, started.elapsed());
        }
        assert!(
            started.elapsed() < READY_WITHIN,
            "{what}: no usable answer within {READY_WITHIN:?}"
        );
        std::thread::sleep(RETRY_EVERY);
    }
}

/// Waits until the problems reported for `file` satisfy `wanted`; returns the last list.
pub(crate) fn diagnostics_until(
    reports: &Receiver<(PathBuf, Vec<Diagnostic>)>,
    file: &Path,
    wanted: impl Fn(&[Diagnostic]) -> bool,
) -> Vec<Diagnostic> {
    let started = Instant::now();
    let mut last = Vec::new();
    while started.elapsed() < READY_WITHIN {
        match reports.recv_timeout(RETRY_EVERY) {
            Ok((path, diagnostics)) if path == file => {
                if wanted(&diagnostics) {
                    return diagnostics;
                }
                last = diagnostics;
            }
            _ => {}
        }
    }
    panic!("the wanted problems never arrived; last: {last:#?}");
}

/// The messages of a raw LSP stream (`Content-Length` framed).
pub(crate) fn frames(raw: &[u8]) -> Vec<Value> {
    let mut messages = Vec::new();
    let mut rest = raw;
    while let Some(split) = rest.windows(4).position(|w| w == b"\r\n\r\n") {
        let headers = String::from_utf8_lossy(&rest[..split]);
        let Some(length) = headers.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())?
        }) else {
            break;
        };
        let body = &rest[split + 4..];
        if body.len() < length {
            break;
        }
        if let Ok(message) = serde_json::from_slice(&body[..length]) {
            messages.push(message);
        }
        rest = &body[length..];
    }
    messages
}

/// Writes the parsed traffic beside the raw logs and prints which server requests and
/// notifications arrived.
pub(crate) fn save_traffic(out: &Path) {
    let server = frames(&std::fs::read(out.join("server.lsp")).unwrap_or_default());
    let client = frames(&std::fs::read(out.join("client.lsp")).unwrap_or_default());
    std::fs::write(
        out.join("server.json"),
        serde_json::to_string_pretty(&server).unwrap(),
    )
    .unwrap();
    std::fs::write(
        out.join("client.json"),
        serde_json::to_string_pretty(&client).unwrap(),
    )
    .unwrap();
    let mut methods: BTreeMap<String, usize> = BTreeMap::new();
    for message in &server {
        if let Some(method) = message.get("method").and_then(Value::as_str) {
            let kind = if message.get("id").is_some() {
                "request"
            } else {
                "notification"
            };
            *methods.entry(format!("{kind} {method}")).or_default() += 1;
        }
    }
    eprintln!("{}: server sent {methods:#?}", out.display());
    // Each request the server sent got an answer, and none is a plain `null` for a method
    // whose result must be something else.
    for request in server
        .iter()
        .filter(|m| m.get("id").is_some() && m.get("method").is_some())
    {
        let id = &request["id"];
        let reply = client
            .iter()
            .find(|m| m.get("id") == Some(id) && m.get("method").is_none());
        assert!(
            reply.is_some(),
            "the server's request got no answer: {request}"
        );
        if request["method"] == "workspace/configuration" {
            let items = request["params"]["items"].as_array().map_or(0, Vec::len);
            let result = &reply.unwrap()["result"];
            assert_eq!(
                result.as_array().map(Vec::len),
                Some(items),
                "workspace/configuration needs one value per item: {result}"
            );
        }
    }
}

/// A server started through `tee`, its file and the problems it reports.
pub(crate) struct Session {
    server: Option<Server>,
    pub(crate) reports: Receiver<(PathBuf, Vec<Diagnostic>)>,
    out: PathBuf,
}

impl Session {
    pub(crate) fn start(program: &Path, args: &[&str], root: &Path, out: PathBuf) -> Self {
        std::fs::create_dir_all(&out).unwrap();
        let server_line = std::iter::once(program.to_string_lossy().into_owned())
            .chain(args.iter().map(|arg| (*arg).to_owned()))
            .map(|word| quote_word(&word))
            .collect::<Vec<_>>()
            .join(" ");
        let piped = format!(
            "tee {} | {server_line} | tee {}",
            quote_word(&out.join("client.lsp").to_string_lossy()),
            quote_word(&out.join("server.lsp").to_string_lossy()),
        );
        let (reported, reports) = channel();
        let on_diagnostics: OnDiagnostics = Box::new(move |path, _version, diagnostics| {
            let _ = reported.send((path, diagnostics));
        });
        let started = Instant::now();
        let server = Server::start(&join_command(&["sh", "-c", &piped]), root, on_diagnostics)
            .expect("the server starts");
        eprintln!(
            "{}: initialize answered in {:?}; capabilities {:#?}",
            program.display(),
            started.elapsed(),
            server.capabilities()
        );
        Self {
            server: Some(server),
            reports,
            out,
        }
    }

    pub(crate) fn server(&mut self) -> &mut Server {
        self.server.as_mut().unwrap()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Stop the server first, and wait for its output to end, so the logs are complete.
        if let Some(server) = self.server.take() {
            let (ended, end) = channel();
            server.on_exit(Box::new(move || {
                let _ = ended.send(());
            }));
            drop(server);
            let _ = end.recv_timeout(REQUEST_TIMEOUT * 2);
        }
        save_traffic(&self.out);
    }
}
