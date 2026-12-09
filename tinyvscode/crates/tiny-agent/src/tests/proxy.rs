//! `Proxy` window discovery, offline handshake, and Unix socket forwarding tests.

use std::os::unix::net::UnixListener;

use serde_json::{Value, json};

use crate::mcp::{Session, serve_connection};
use crate::proxy::{Proxy, set_client_meta};
use crate::rpc::INVALID_PARAMS;
use crate::socket;
use crate::tools::TOOLS;
use crate::window::ClientInfo;

use super::{FakeWindow, TempDir, call_tool, result_texts};

#[test]
fn proxy_completes_handshake_and_lists_tools_with_no_window_open() {
    let home = TempDir::new("nowin-home");
    let cwd = TempDir::new("nowin-cwd");
    let mut proxy = Proxy::new(home.path(), cwd.path(), None);

    let init = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-03-26", "clientInfo": { "name": "codex", "version": "0.9" } }
    });
    let r1 = proxy.answer(&init.to_string()).unwrap();
    assert_eq!(r1["result"]["serverInfo"]["name"], "tinyeditor");

    let list = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
    let r2 = proxy.answer(&list.to_string()).unwrap();
    assert_eq!(r2["result"]["tools"].as_array().unwrap().len(), TOOLS.len());

    let bad =
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "nope" } });
    let r3 = proxy.answer(&bad.to_string()).unwrap();
    assert_eq!(r3["error"]["code"], INVALID_PARAMS);

    let read = json!({
        "jsonrpc": "2.0", "id": 4, "method": "tools/call",
        "params": { "name": "read", "arguments": { "path": "a.rs" } }
    });
    let r4 = proxy.answer(&read.to_string()).unwrap();
    assert_eq!(r4["result"]["isError"], true);
    assert!(result_texts(&r4)[0].contains("No tinyeditor window is open"));
}

#[test]
fn proxy_routes_over_socket_picks_deepest_ancestor_and_carries_client_name() {
    let home = TempDir::new("sock");
    let outer = TempDir::new("outer");
    let inner = outer.path().join("crates/sub");
    let target = inner.join("src");
    std::fs::create_dir_all(&target).unwrap();

    let sock_outer = socket::bind_path(home.path(), outer.path(), 100_001).unwrap();
    let sock_inner = socket::bind_path(home.path(), &inner, 100_002).unwrap();
    let _l_outer = UnixListener::bind(&sock_outer).unwrap();
    let l_inner = UnixListener::bind(&sock_inner).unwrap();

    let server = std::thread::spawn(move || {
        let (stream, _) = l_inner.accept().unwrap();
        let mut win = FakeWindow::with_files(&[("hello.txt", "from inner unsaved\n", true)]);
        serve_connection(stream, &mut win).unwrap();
        win
    });

    let mut proxy = Proxy::new(home.path(), &target, None);
    let init = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-03-26", "clientInfo": { "name": "cursor", "version": "2.0" } }
    });
    proxy.answer(&init.to_string()).unwrap();
    let call = json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": { "name": "read", "arguments": { "path": "hello.txt" } }
    });
    let reply = proxy.answer(&call.to_string()).unwrap();
    drop(proxy);

    let win = server.join().unwrap();
    assert_eq!(reply["result"]["isError"], false);
    assert_eq!(result_texts(&reply)[1], "from inner unsaved\n");
    assert_eq!(
        win.calls,
        vec![("read".to_owned(), Some("cursor".to_owned()))]
    );
}

#[test]
fn client_meta_preserves_other_fields_and_clears_spoofed_client() {
    let info = ClientInfo {
        name: "claude-code".to_owned(),
        version: Some("1.0".to_owned()),
    };
    let mut params = serde_json::Map::new();
    params.insert("_meta".to_owned(), json!({ "progressToken": 9 }));
    set_client_meta(&mut params, Some(&info));
    assert_eq!(params["_meta"]["progressToken"], 9);
    assert_eq!(ClientInfo::from_call_meta(&params), Some(info));

    set_client_meta(&mut params, None);
    assert_eq!(ClientInfo::from_call_meta(&params), None);
    assert_eq!(params["_meta"]["progressToken"], 9);
}

#[test]
fn notify_rejects_duplicate_button_ids_and_bogus_window_answer() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[]);

    let dup = session
        .answer(
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": crate::mcp::SYSTEM_NOTIFY_METHOD,
                "params": {
                    "title": "Pick",
                    "buttons": [{ "id": "same", "label": "One" }, { "id": "same", "label": "Two" }]
                }
            })
            .to_string(),
            &mut win,
        )
        .unwrap();
    assert_eq!(dup["result"]["isError"], true);
    assert!(result_texts(&dup)[0].contains("twice"));

    win.answer_button = Some("ghost".to_owned());
    let ghost = session
        .answer(
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": crate::mcp::SYSTEM_NOTIFY_METHOD,
                "params": { "title": "Pick", "buttons": [{ "id": "real", "label": "Real" }] }
            })
            .to_string(),
            &mut win,
        )
        .unwrap();
    assert_eq!(ghost["result"]["isError"], true);
    assert!(result_texts(&ghost)[0].contains("ghost"));
}

#[test]
fn search_path_filter_narrows_and_rejects_escape() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[
        ("crates/a/lib.rs", "mark\n", false),
        ("crates/ab/lib.rs", "mark\n", false),
    ]);

    let ok = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "search", "arguments": { "text": "mark", "path": "crates/a" } }),
    );
    let body: Value = serde_json::from_str(&result_texts(&ok)[0]).unwrap();
    let hits = body["matches"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["path"], "crates/a/lib.rs");

    let bad = call_tool(
        &mut session,
        &mut win,
        json!({ "name": "search", "arguments": { "text": "mark", "path": "../out" } }),
    );
    assert_eq!(bad["result"]["isError"], true);
}
