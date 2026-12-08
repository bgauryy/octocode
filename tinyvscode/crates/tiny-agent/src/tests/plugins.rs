//! Dynamic plugin `MCP` tool tests (`plugin__<id>__<tool>`, `.agent-tools.json`, proxy forwarding).

use std::os::unix::net::UnixListener;
use std::path::Path;

use serde_json::{Value, json};

use crate::mcp::serve_connection;
use crate::plugin_tools::{DynamicToolSpec, load_index, split_mcp_plugin_tool, write_index_atomic};
use crate::proxy::Proxy;
use crate::rpc::INVALID_PARAMS;
use crate::socket;
use crate::tools::TOOLS;

use super::{FakeWindow, TempDir, result_texts};

/// A tool of the plugin installed at `<home>/plugins/todo-radar` (created here).
fn sample_plugin_tool(home: &Path) -> DynamicToolSpec {
    let plugin_dir = home.join("plugins").join("todo-radar");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(plugin_dir.join("plugin.toml"), "").unwrap();
    DynamicToolSpec {
        plugin_dir,
        plugin_id: "todo-radar".to_owned(),
        tool_name: "list_todos".to_owned(),
        description: "List structured TODO markers in the open workspace.".to_owned(),
        read_only: true,
        input_schema: json!({
            "type": "object",
            "properties": {
                "tag": { "type": "string", "minLength": 1 }
            },
            "required": ["tag"],
            "additionalProperties": false
        }),
    }
}

#[test]
fn agent_tools_index_round_trips_atomically_and_namespaces_names() {
    let home = TempDir::new("plugin-idx");
    assert!(load_index(home.path()).is_empty());

    let spec = sample_plugin_tool(home.path());
    assert_eq!(spec.mcp_name(), "plugin__todo-radar__list_todos");
    assert_eq!(
        split_mcp_plugin_tool("plugin__todo-radar__list_todos"),
        Some(("todo-radar", "list_todos"))
    );
    assert_eq!(split_mcp_plugin_tool("read"), None);
    assert_eq!(split_mcp_plugin_tool("plugin__bad"), None);
    assert_eq!(split_mcp_plugin_tool("plugin__a__b__c"), None);

    write_index_atomic(home.path(), std::slice::from_ref(&spec)).unwrap();
    let loaded = load_index(home.path());
    assert_eq!(loaded, vec![spec]);
}

#[test]
fn proxy_lists_and_validates_plugin_tools_from_index_before_forwarding() {
    let home = TempDir::new("plugin-proxy");
    let cwd = TempDir::new("plugin-cwd");
    let spec = sample_plugin_tool(home.path());
    write_index_atomic(home.path(), std::slice::from_ref(&spec)).unwrap();

    let mut proxy = Proxy::new(home.path(), cwd.path(), None);
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let reply = proxy.answer(&list.to_string()).unwrap();
    let tools = reply["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), TOOLS.len() + 1);
    assert_eq!(
        tools.last().unwrap()["name"],
        "plugin__todo-radar__list_todos"
    );

    // Missing required `tag` is rejected at the proxy before any window socket is needed.
    let invalid = json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": { "name": "plugin__todo-radar__list_todos", "arguments": {} }
    });
    let err_reply = proxy.answer(&invalid.to_string()).unwrap();
    assert_eq!(err_reply["error"]["code"], INVALID_PARAMS);
    assert!(
        err_reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("`tag`")
    );
}

#[test]
fn proxy_forwards_plugin_tool_call_over_socket_to_matching_window() {
    let home = TempDir::new("plugin-sock");
    let work = TempDir::new("plugin-work");
    let spec = sample_plugin_tool(home.path());
    write_index_atomic(home.path(), std::slice::from_ref(&spec)).unwrap();

    let sock = socket::bind_path(home.path(), work.path(), 970_001).unwrap();
    let listener = UnixListener::bind(&sock).unwrap();
    let spec_server = spec.clone();

    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut win = FakeWindow::with_files(&[]);
        win.dynamic_tools.push(spec_server);
        serve_connection(stream, &mut win).unwrap();
        win
    });

    let mut proxy = Proxy::new(home.path(), work.path(), None);
    let init = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-03-26", "clientInfo": { "name": "claude-code" } }
    });
    proxy.answer(&init.to_string()).unwrap();
    let call = json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {
            "name": "plugin__todo-radar__list_todos",
            "arguments": { "tag": "FIXME" }
        }
    });
    let reply = proxy.answer(&call.to_string()).unwrap();
    drop(proxy);

    let win = server.join().unwrap();
    assert_eq!(reply["result"]["isError"], false);
    let payload: Value = serde_json::from_str(&result_texts(&reply)[0]).unwrap();
    assert_eq!(payload["plugin"], "todo-radar");
    assert_eq!(payload["tool"], "list_todos");
    assert_eq!(payload["args"]["tag"], "FIXME");
    assert_eq!(
        win.calls,
        vec![("plugin_tool".to_owned(), Some("claude-code".to_owned()))]
    );
}

#[test]
fn proxy_hides_tools_of_a_plugin_whose_folder_is_gone() {
    let home = TempDir::new("plugin-gone");
    let cwd = TempDir::new("plugin-gone-cwd");
    let spec = sample_plugin_tool(home.path());
    write_index_atomic(home.path(), std::slice::from_ref(&spec)).unwrap();
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string();
    let names = |proxy: &mut Proxy| -> Vec<String> {
        proxy.answer(&list).unwrap()["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let mut kept = Proxy::new(home.path(), cwd.path(), None);
    assert!(names(&mut kept).contains(&spec.mcp_name()));

    // Uninstalled without rewriting the index (a CLI of an older version, a crashed window).
    std::fs::remove_dir_all(&spec.plugin_dir).unwrap();
    assert_eq!(load_index(home.path()), Vec::new());
    let mut fresh = Proxy::new(home.path(), cwd.path(), None);
    for proxy in [&mut kept, &mut fresh] {
        let listed = names(proxy);
        assert_eq!(listed.len(), TOOLS.len(), "{listed:?}");
        let call = json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": spec.mcp_name(), "arguments": { "tag": "TODO" } }
        });
        let reply = proxy.answer(&call.to_string()).unwrap();
        assert!(reply.get("error").is_some(), "{reply}");
    }
}

#[test]
fn discovery_tracks_the_live_workspace_catalog_and_restores_offline_index() {
    use crate::{LocalListener, mcp::serve_local};

    let home = TempDir::new("live-plugin-catalog");
    let cwd = TempDir::new("live-plugin-catalog-cwd");
    let spec = sample_plugin_tool(home.path());
    write_index_atomic(home.path(), std::slice::from_ref(&spec)).unwrap();
    let plugin = spec.mcp_name();
    let endpoint = home.path().join("workspace.endpoint");
    let list = json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}).to_string();
    let reports_plugin = |value: &Value| {
        value["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["name"] == plugin)
    };
    let mut proxy = Proxy::new(home.path(), cwd.path(), Some(endpoint.clone()));
    assert!(reports_plugin(&proxy.answer(&list).unwrap()));

    let headless = LocalListener::bind_loopback_token(&endpoint).unwrap();
    let socket_thread = std::thread::spawn(move || {
        let mut window = FakeWindow::with_files(&[]);
        serve_local(headless.accept().unwrap(), &mut window).unwrap();
    });
    assert!(!reports_plugin(&proxy.answer(&list).unwrap()));
    socket_thread.join().unwrap();
    // A stale endpoint must not permanently hide the offline catalog.
    assert!(reports_plugin(&proxy.answer(&list).unwrap()));
    std::fs::remove_file(&endpoint).unwrap();

    let gui = LocalListener::bind_loopback_token(&endpoint).unwrap();
    let socket_thread = std::thread::spawn(move || {
        let mut window = FakeWindow::with_files(&[]);
        window.dynamic_tools = vec![spec];
        serve_local(gui.accept().unwrap(), &mut window).unwrap();
    });
    let mut stdout = Vec::new();
    proxy
        .run_concurrent(std::io::Cursor::new(format!("{list}\n")), &mut stdout)
        .unwrap();
    assert!(reports_plugin(&serde_json::from_slice(&stdout).unwrap()));
    socket_thread.join().unwrap();
}
