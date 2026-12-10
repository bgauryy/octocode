//! Real framed stdio traffic: startup events, interactive replies and semantic queries.
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use tiny_lsp::{Server, ServerEvent};

#[test]
fn startup_events_actions_progress_and_tokens_use_the_live_transport() {
    let base =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/lsp-server-events");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ui_events.py");
    let command = tiny_lsp::join_command(&[
        "/usr/bin/python3".into(),
        fixture.to_string_lossy().into_owned(),
    ]);
    let (tx, rx) = mpsc::channel::<ServerEvent>();
    let mut server = Server::start_roots_with_events(
        &command,
        dir.path(),
        &[],
        Box::new(|_, _, _| {}),
        Some(Arc::new(move |event| {
            tx.send(event).unwrap();
        })),
    )
    .unwrap();
    let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(next().method, "window/logMessage");
    assert_eq!(next().params["message"], "LSP warning reached editor");
    let progress = next();
    let mut choice = next();
    choice
        .reply
        .take()
        .unwrap()
        .answer(choice.params["actions"][0].clone());
    assert_eq!(next().params["message"], "LSP action accepted");
    progress.cancel.unwrap().cancel();
    assert_eq!(next().params["value"]["kind"], "end");
    let file = dir.path().join("example.rs");
    server.open(&file, "rust", "fn demo() {}\n").unwrap();
    let (tx, rx) = mpsc::channel();
    server
        .semantic_tokens(&file, (0, 1), move |result| {
            tx.send(result).unwrap();
        })
        .unwrap();
    let tokens = rx.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
    assert_eq!(tokens.len(), 2);
    assert_eq!(tokens[1].kind.as_ref(), "function");
    assert_eq!(tokens[1].start, 3);
    assert_eq!(json!(tokens[1].length), 4);
    server.close(&file).unwrap();
}
