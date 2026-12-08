//! Tests for the client, against small language servers written in Python (`*.py` here).

mod lifecycle;
mod robustness;
mod scripted;
mod sync;
mod units;
mod workspace_symbol;
mod zero_copy;

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

use super::{Diagnostic, OnDiagnostics, REQUEST_TIMEOUT, Server};
use crate::test_dir::TestDir;

/// A language server in a few lines of Python: it answers `initialize`, reports one
/// error and one warning for every opened or changed file, and says every symbol is
/// defined at line 3, column 5 of `other.rs` beside the asked file.
///
/// Hover by line: 0 nothing, 5 the client's advertised `textDocument` capabilities as
/// JSON, 6 the client's answers to the requests the server sent at `initialize`, 7 a body
/// that is not JSON before its answer, 11 a header block without a length (and no
/// answer), 9 held until cancelled, 8 exits the server, else a code block and docs.
/// Opening a file named `exit-now.rs` exits the server without a request waiting.
/// Completion and signature help echo the request's `context`; resolve adds docs. A
/// `$/cancelRequest` is reported as a diagnostic for `/cancelled`.
const SERVER: &str = include_str!("server.py");

/// A server that stops reading once it is initialized, after asking more than a pipe
/// holds, so the client's replies fill its input; then it reports `/flooded`.
const DEAF_SERVER: &str = include_str!("deaf_server.py");

/// A server that keeps each document by applying what it is sent (see `sync.rs`).
const SYNC_SERVER: &str = include_str!("sync_server.py");

/// A server that records raw `didChange` frame sizes and `didSave` payloads (see `zero_copy.rs`).
const DELTA_SERVER: &str = include_str!("delta_server.py");

/// A single-threaded server: when a message bigger than a pipe starts arriving, it asks
/// the client something and writes far more than a pipe holds before it reads on.
const FLOODING_SERVER: &str = include_str!("flooding_server.py");

fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|program| {
        Command::new(program)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

/// Runs `ask` with a sender and waits for what the callback sends.
fn answer_of<T: Send + 'static>(ask: impl FnOnce(Sender<T>)) -> T {
    let (sender, receiver) = channel();
    ask(sender);
    receiver.recv_timeout(REQUEST_TIMEOUT).unwrap()
}

/// How many requests wait for an answer.
fn waiting(server: &Server) -> usize {
    server
        .pending
        .lock()
        .unwrap()
        .as_ref()
        .map_or(0, |live| live.requests.len())
}

/// The problems a server reports, as the callback hands them over.
type Reports = Receiver<(PathBuf, Vec<Diagnostic>)>;

/// [`SERVER`] started in a scratch folder, with `a.rs` (text `x`) open and its first report
/// read.
struct Scripted {
    _dir: TestDir,
    server: Server,
    reports: Reports,
    file: PathBuf,
}

/// Starts [`SERVER`]; `None` (with a note) when there is no python to play it.
fn scripted(label: &str) -> Option<Scripted> {
    let Some(python) = python() else {
        eprintln!("skipped: no python to play the language server");
        return None;
    };
    let dir = TestDir::new(label);
    let root = dir.path().to_path_buf();
    std::fs::write(root.join("server.py"), SERVER).unwrap();
    let (reported, reports) = channel();
    let on_diagnostics: OnDiagnostics = Box::new(move |path, _version, diagnostics| {
        let _ = reported.send((path, diagnostics));
    });
    let mut server = Server::start(&format!("{python} server.py"), &root, on_diagnostics).unwrap();
    let file = root.join("a.rs");
    server.open(&file, "rust", "x").unwrap();
    reports.recv_timeout(REQUEST_TIMEOUT).unwrap();
    Some(Scripted {
        _dir: dir,
        server,
        reports,
        file,
    })
}
