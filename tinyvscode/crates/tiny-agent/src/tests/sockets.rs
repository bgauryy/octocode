//! Socket bind/discovery, long-home fallback, stale socket skip, and bounded line reader tests.

use std::os::unix::net::UnixListener;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::mcp::{Session, serve_connection};
use crate::proxy::Proxy;
use crate::rpc::{INVALID_REQUEST, parse, read_line_bounded};
use crate::socket;

use super::{FakeWindow, TempDir, call_tool, result_texts};

#[test]
fn bind_path_replaces_leftover_socket_and_discovers_candidates() {
    let home = TempDir::new("bind");
    let root = TempDir::new("root");
    let first = socket::bind_path(home.path(), root.path(), 400_001).unwrap();
    let listener = UnixListener::bind(&first).unwrap();
    drop(listener);
    assert!(first.exists());

    let rebound = socket::bind_path(home.path(), root.path(), 400_001).unwrap();
    assert_eq!(rebound, first);
    let _live = UnixListener::bind(&rebound).unwrap();

    let found = socket::discover(home.path(), root.path()).unwrap();
    assert_eq!(found.as_deref(), Some(rebound.as_path()));
}

#[test]
fn long_home_falls_back_to_private_dir_and_discovers_it() {
    let base = TempDir::new("fb");
    let long_seg = "x".repeat(95);
    let home = base.path().join(long_seg);
    let root = TempDir::new("fb-root");
    // Unix `sockaddr_un.sun_path` caps total socket length at 103 bytes on Darwin (`FALLBACK_BASE = "/tmp"`).
    let fallback_base = tempfile::Builder::new()
        .prefix("ta-fb-")
        .tempdir_in(socket::FALLBACK_BASE)
        .unwrap();

    let sock = socket::bind_path_in(&home, root.path(), 500_001, fallback_base.path()).unwrap();
    assert!(sock.starts_with(fallback_base.path()));
    let _listener = UnixListener::bind(&sock).unwrap();

    let found = socket::discover_in(&home, root.path(), fallback_base.path()).unwrap();
    assert_eq!(found.as_deref(), Some(sock.as_path()));
}

#[test]
fn relative_home_publishes_an_endpoint_independent_of_working_directory() {
    let fixture = tempfile::tempdir().unwrap();
    let home = fixture.path().canonicalize().unwrap().join("home");
    let cwd = std::env::current_dir().unwrap();
    let common = cwd.ancestors().find(|dir| home.starts_with(dir)).unwrap();
    let mut relative_home = PathBuf::new();
    for _ in cwd.strip_prefix(common).unwrap().components() {
        relative_home.push("..");
    }
    relative_home.push(home.strip_prefix(common).unwrap());

    let endpoint = socket::bind_path(&relative_home, fixture.path(), std::process::id()).unwrap();
    assert!(
        endpoint.is_absolute(),
        "published endpoint: {}",
        endpoint.display()
    );
    socket::check_socket_path(&endpoint).unwrap();
}

#[test]
fn proxy_skips_stale_refused_socket_and_reports_closed_connection() {
    let home = TempDir::new("stale");
    let root = TempDir::new("stale-root");
    let stale_sock = socket::bind_path(home.path(), root.path(), 600_001).unwrap();
    let dead = UnixListener::bind(&stale_sock).unwrap();
    drop(dead);

    let mut proxy = Proxy::new(home.path(), root.path(), None);
    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "context" } });
    let reply = proxy.answer(&call.to_string()).unwrap();
    assert_eq!(reply["result"]["isError"], true);
    assert!(result_texts(&reply)[0].contains("socket file(s) were found"));

    // Now start a live listener that accepts, reads the request frame, and closes without replying.
    let drop_sock = socket::bind_path(home.path(), root.path(), 600_002).unwrap();
    let listener = UnixListener::bind(&drop_sock).unwrap();
    let dropper = std::thread::spawn(move || {
        let (conn, _) = listener.accept().unwrap();
        let mut reader = std::io::BufReader::new(conn);
        let _ = crate::rpc::read_line(&mut reader);
    });
    let mut direct = Proxy::new(home.path(), root.path(), Some(drop_sock));
    let lost = direct.answer(&call.to_string()).unwrap();
    dropper.join().unwrap();
    assert_eq!(lost["result"]["isError"], true);
    assert!(result_texts(&lost)[0].contains("closed the connection before answering"));
}

#[test]
fn proxy_run_serves_newline_delimited_stdio_and_oversized_line_recovers() {
    let home = TempDir::new("stdio");
    let cwd = TempDir::new("stdio-cwd");
    let mut proxy = Proxy::new(home.path(), cwd.path(), None);
    let input = concat!(
        "\n",
        r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        "\n",
    );
    let mut out = Vec::new();
    proxy
        .run(&mut std::io::Cursor::new(input), &mut out)
        .unwrap();
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[1]["id"], 2);

    // Bounded reader rejects oversized line and frames next line cleanly.
    let mut cursor = std::io::Cursor::new(
        b"0123456789abcdef\n{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"ping\"}\n".to_vec(),
    );
    let first = read_line_bounded(&mut cursor, 8).unwrap().unwrap();
    match parse(&first) {
        crate::rpc::Incoming::Invalid { error, .. } => assert_eq!(error.code, INVALID_REQUEST),
        other => panic!("expected Invalid, got {other:?}"),
    }
    let second = read_line_bounded(&mut cursor, 128).unwrap().unwrap();
    assert!(matches!(
        parse(&second),
        crate::rpc::Incoming::Request { .. }
    ));
}

#[test]
fn open_without_line_or_diff_and_empty_file_read_behave() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[("empty.txt", "", false)]);

    let empty = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "read", "arguments": { "path": "empty.txt" } }),
    );
    let head: Value = serde_json::from_str(&result_texts(&empty)[0]).unwrap();
    assert_eq!(head["totalLines"], 0);
    assert!(head.get("nextLine").is_none());

    call_tool(
        &mut session,
        &mut win,
        json!({ "name": "open", "arguments": { "path": "empty.txt" } }),
    );
    assert_eq!(win.opened, vec![("empty.txt".to_owned(), None, false)]);
}

#[test]
fn kept_connection_preserves_search_pages_across_proxy_calls() {
    let home = TempDir::new("keep-home");
    let work = TempDir::new("keep-work");
    let sock = socket::bind_path(home.path(), work.path(), 700_001).unwrap();
    let listener = UnixListener::bind(&sock).unwrap();

    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut win = FakeWindow::with_files(&[("a.rs", "hit 1\nhit 2\nhit 3\n", false)]);
        serve_connection(stream, &mut win).unwrap();
        win.search_runs
    });

    let mut proxy = Proxy::new(home.path(), work.path(), None);
    let p1 = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "search", "arguments": { "text": "hit", "limit": 2 } }
    });
    let r1 = proxy.answer(&p1.to_string()).unwrap();
    let b1: Value = serde_json::from_str(&result_texts(&r1)[0]).unwrap();
    assert_eq!(b1["nextOffset"], 2);

    let p2 = json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": { "name": "search", "arguments": { "text": "hit", "offset": 2, "limit": 2 } }
    });
    let r2 = proxy.answer(&p2.to_string()).unwrap();
    let b2: Value = serde_json::from_str(&result_texts(&r2)[0]).unwrap();
    assert_eq!(b2["matches"].as_array().unwrap().len(), 1);
    drop(proxy);

    assert_eq!(server.join().unwrap(), 1);
}

#[test]
fn stale_socket_env_falls_back_to_restarted_workspace_window() {
    let home = TempDir::new("restart-home");
    let work = TempDir::new("restart-work");
    let old_sock = socket::bind_path(home.path(), work.path(), 800_001).unwrap();
    let dead_listener = UnixListener::bind(&old_sock).unwrap();
    drop(dead_listener);

    let new_sock = socket::bind_path(home.path(), work.path(), 800_002).unwrap();
    let live_listener = UnixListener::bind(&new_sock).unwrap();
    let server = std::thread::spawn(move || {
        let (stream, _) = live_listener.accept().unwrap();
        let mut win = FakeWindow::with_files(&[("main.rs", "fn main() {}\n", false)]);
        serve_connection(stream, &mut win).unwrap();
    });

    // Simulate a persistent shell whose inherited TINYEDITOR_SOCKET still names `old_sock`.
    let mut proxy = Proxy::new(home.path(), work.path(), Some(old_sock));
    let req = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "context", "arguments": {} }
    });
    let reply = proxy.answer(&req.to_string()).unwrap();
    assert_ne!(reply["result"]["isError"], true);
    drop(proxy);
    server.join().unwrap();
}
