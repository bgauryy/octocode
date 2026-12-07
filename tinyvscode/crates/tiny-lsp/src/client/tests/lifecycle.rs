//! The end of a connection as its own event, and a server that stops reading its input:
//! no call waits for it, a request's deadline counts from the call, and Drop returns at once.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use super::{DEAF_SERVER, python, scripted};
use crate::client::transport::{MAX_QUEUED_BYTES, NOT_READING};
use crate::client::{REQUEST_TIMEOUT, SHUTDOWN_GRACE, Server};
use crate::test_dir::TestDir;

/// Registers an exit callback that counts its runs and signals each.
fn watch_exit(server: &Server, runs: &Arc<AtomicUsize>) -> Receiver<()> {
    let (exited, exit) = channel();
    let runs = Arc::clone(runs);
    server.on_exit(Box::new(move || {
        runs.fetch_add(1, Ordering::SeqCst);
        let _ = exited.send(());
    }));
    exit
}

#[test]
fn an_idle_server_that_exits_is_reported_once_without_a_request() {
    let Some(scripted) = scripted("idle-exit") else {
        return;
    };
    let mut server = scripted.server;
    let runs = Arc::new(AtomicUsize::new(0));
    let first = watch_exit(&server, &runs);
    let second = watch_exit(&server, &runs);
    // A notice, not a request: nothing waits for an answer when the server goes.
    server
        .open(&scripted.file.with_file_name("exit-now.rs"), "rust", "")
        .unwrap();
    first.recv_timeout(REQUEST_TIMEOUT).unwrap();
    second.recv_timeout(REQUEST_TIMEOUT).unwrap();
    assert!(server.has_exited());
    // Registered after the end: runs at once, on this thread.
    let late = watch_exit(&server, &runs);
    assert_eq!(late.try_recv(), Ok(()));
    drop(server);
    assert_eq!(
        runs.load(Ordering::SeqCst),
        3,
        "each callback runs exactly once"
    );
}

#[test]
fn dropping_a_server_ends_its_connection() {
    let Some(scripted) = scripted("drop-exit") else {
        return;
    };
    let runs = Arc::new(AtomicUsize::new(0));
    let exit = watch_exit(&scripted.server, &runs);
    drop(scripted.server);
    exit.recv_timeout(REQUEST_TIMEOUT).unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

/// Before the transport queued its writes, `open` wrote to the pipe on the caller's thread
/// and never returned once the server stopped reading; a request's deadline started only
/// after that write.
#[test]
fn a_server_that_stops_reading_never_blocks_the_caller() {
    let Some(python) = python() else {
        eprintln!("skipped: no python to play the language server");
        return;
    };
    let dir = TestDir::new("stuck");
    let root = dir.path().to_path_buf();
    std::fs::write(root.join("server.py"), DEAF_SERVER).unwrap();
    let (flooded, input_full) = channel();
    let server = Server::start(
        &format!("{python} server.py"),
        &root,
        Box::new(move |_, _, _| {
            let _ = flooded.send(());
        }),
    )
    .unwrap();
    // The server has stopped reading, and the client's replies fill its input.
    input_full.recv_timeout(REQUEST_TIMEOUT).unwrap();
    let runs = Arc::new(AtomicUsize::new(0));
    let exit = watch_exit(&server, &runs);

    let (done, finished) = channel();
    let caller = std::thread::spawn(move || {
        let mut server = server;
        let file = root.join("big.rs");
        // Larger than any pipe: written by the writer thread, never by this one.
        server.open(&file, "rust", &"x".repeat(8 << 20)).unwrap();
        let asked = Instant::now();
        let definition = server.definition(&file, 1, 1);
        let waited = asked.elapsed();
        // More than the queue has room for is refused, and the server keeps its version.
        let refused = server.change(&file, &"y".repeat(MAX_QUEUED_BYTES - (4 << 20)));
        let version = server.version(&file);
        let dropping = Instant::now();
        drop(server);
        let _ = done.send((
            definition.is_err(),
            waited,
            refused.map_err(|err| err.to_string()),
            version,
            dropping.elapsed(),
        ));
    });
    let (definition_failed, waited, refused, version, dropped_in) = finished
        .recv_timeout(REQUEST_TIMEOUT * 3)
        .expect("a call waited for the server's input");
    caller.join().unwrap();
    assert!(definition_failed);
    assert!(
        waited < REQUEST_TIMEOUT * 2,
        "the deadline counted from the call: {waited:?}"
    );
    assert_eq!(refused, Err(NOT_READING.to_owned()));
    assert_eq!(version, Some(1));
    assert!(
        dropped_in < SHUTDOWN_GRACE,
        "Drop waited for the process: {dropped_in:?}"
    );
    // The process is stopped after the grace, off the caller's thread.
    exit.recv_timeout(SHUTDOWN_GRACE + REQUEST_TIMEOUT).unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}
