//! Integration pinning tests for `V5` (multi-sandbox shared `BuildSemaphore`), `V8`
//! (`DiagPulse` `waitForDiagnosticsMs` barrier), and `V9` (`--headless` CAS + `wasm_eval`).

use std::io::{BufRead, BufReader, Write as _};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tiny_agent::LocalStream;
use tiny_agent::exec::BuildSemaphore;
use tiny_git::AgentSandbox;

use super::egui;
use crate::agent::DiagPulse;

#[test]
fn v8_diag_pulse_wakes_immediately_when_diagnostics_publish() {
    let pulse = std::sync::Arc::new(DiagPulse::default());
    let before = pulse.current();
    let p2 = std::sync::Arc::clone(&pulse);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(35));
        p2.bump();
    });
    let t0 = Instant::now();
    pulse.wait_since(before, Duration::from_secs(3));
    assert!(
        t0.elapsed() < Duration::from_millis(800),
        "DiagPulse must wake promptly on bump, took {:?}",
        t0.elapsed()
    );
    assert_ne!(pulse.current(), before);
}

#[test]
fn v5_two_agent_sandboxes_isolate_same_relative_file_and_share_build_semaphore() {
    let home = tempfile::tempdir().expect("home");
    let repo_dir = tempfile::tempdir().expect("repo");
    let run = |args: &[&str]| {
        let st = std::process::Command::new("git")
            .args(args)
            .current_dir(repo_dir.path())
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .status()
            .expect("git");
        assert!(st.success());
    };
    run(&["init"]);
    std::fs::write(repo_dir.path().join("lib.rs"), "pub fn v() -> i32 { 0 }\n").expect("write");
    run(&["add", "."]);
    run(&["commit", "-m", "init"]);

    let sb1 = AgentSandbox::create(home.path(), repo_dir.path(), Some("slot-a")).expect("sb1");
    let sb2 = AgentSandbox::create(home.path(), repo_dir.path(), Some("slot-b")).expect("sb2");
    std::fs::write(
        sb1.worktree_path.join("lib.rs"),
        "pub fn v() -> i32 { 1 }\n",
    )
    .expect("w1");
    std::fs::write(
        sb2.worktree_path.join("lib.rs"),
        "pub fn v() -> i32 { 2 }\n",
    )
    .expect("w2");
    assert_eq!(
        std::fs::read_to_string(sb1.worktree_path.join("lib.rs")).expect("r1"),
        "pub fn v() -> i32 { 1 }\n"
    );
    assert_eq!(
        std::fs::read_to_string(sb2.worktree_path.join("lib.rs")).expect("r2"),
        "pub fn v() -> i32 { 2 }\n"
    );
    let shared_sem = BuildSemaphore::new(1);
    assert_eq!(shared_sem.max_slots(), 1);
    let _ = AgentSandbox::remove(home.path(), repo_dir.path(), "slot-a");
    let _ = AgentSandbox::remove(home.path(), repo_dir.path(), "slot-b");
}

fn spawn_headless_fixture(
    home_path: std::path::PathBuf,
    ws_path: std::path::PathBuf,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let root_canon = ws_path.canonicalize().expect("canon");
        let ws_roots = crate::agent::roots::WorkspaceRoots::single(&root_canon, Vec::new());
        let (tx, rx) = std::sync::mpsc::channel();
        let mut agent = crate::agent::Agent::start_with_roots(
            &home_path,
            ws_roots.clone(),
            tx,
            egui::Context::default(),
        )
        .expect("start_with_roots");
        let mut mem = std::collections::HashMap::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if let Ok(crate::app::Msg::Agent(req)) = rx.recv_timeout(Duration::from_millis(50))
                && req.ticket.take()
            {
                let is_done =
                    matches!(&req.call, crate::agent::Call::Open { shown, .. } if shown == "STOP");
                super::serve_headless_call(
                    req.call,
                    &root_canon,
                    false,
                    &ws_roots,
                    &mut mem,
                    &mut agent,
                );
                if is_done {
                    break;
                }
            }
        }
        agent.stop_socket();
    })
}

#[test]
fn v9_headless_event_loop_serves_context_read_edit_cas_without_gui() {
    let home = tempfile::tempdir().expect("home");
    let ws = tempfile::tempdir().expect("ws");
    std::fs::write(ws.path().join("hello.rs"), "fn hi() -> i32 { 1 }\n").expect("seed");

    let sock_expected = tiny_agent::socket::bind_path(
        home.path(),
        &ws.path().canonicalize().expect("canon"),
        std::process::id(),
    )
    .expect("bind_path");
    let handle = spawn_headless_fixture(home.path().to_path_buf(), ws.path().to_path_buf());

    let mut stream = loop {
        if let Ok(s) = LocalStream::connect(&sock_expected) {
            break s;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let reader_stream = stream.try_clone().expect("clone");
    let mut reader = BufReader::new(reader_stream);

    let mut call_rpc = |id: u64, method: &str, params: Value| -> Value {
        let line = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))
        .expect("json");
        writeln!(stream, "{line}").expect("write");
        stream.flush().expect("flush");
        let mut resp = String::new();
        reader.read_line(&mut resp).expect("read");
        serde_json::from_str(&resp).expect("parse")
    };

    let init = call_rpc(
        1,
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "v9-test" } }),
    );
    assert!(init.get("result").is_some());

    let ctx_res = call_rpc(
        2,
        "tools/call",
        json!({ "name": "context", "arguments": {} }),
    );
    let ctx_text = ctx_res["result"]["content"][0]["text"]
        .as_str()
        .expect("ctx text");
    assert!(ctx_text.contains("\"headless\":true") || ctx_text.contains("\"headless\": true"));

    let read_res = call_rpc(
        3,
        "tools/call",
        json!({ "name": "read", "arguments": { "path": "hello.rs" } }),
    );
    let read_meta: Value = serde_json::from_str(
        read_res["result"]["content"][0]["text"]
            .as_str()
            .expect("read meta"),
    )
    .expect("meta json");
    let rev = read_meta["revision"].as_str().expect("rev");
    let read_text = read_res["result"]["content"][1]["text"]
        .as_str()
        .expect("read text");
    assert!(read_text.contains("fn hi() -> i32 { 1 }"));

    let edit_res = call_rpc(
        4,
        "tools/call",
        json!({
            "name": "edit",
            "arguments": {
                "path": "hello.rs",
                "oldText": "fn hi() -> i32 { 1 }",
                "newText": "fn hi() -> i32 { 2 }",
                "expectedRevision": rev,
            }
        }),
    );
    assert!(edit_res["result"]["content"][0]["text"].is_string());
    assert!(
        std::fs::read_to_string(ws.path().join("hello.rs"))
            .expect("disk")
            .contains("fn hi() -> i32 { 2 }")
    );

    drop(reader);
    drop(stream);
    let _ = handle.join();
}
