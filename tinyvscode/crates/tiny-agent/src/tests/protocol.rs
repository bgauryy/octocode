//! JSON-RPC and `MCP` handshake / `tools/list` protocol tests.

use serde_json::{Value, json};

use crate::mcp::{SUPPORTED_VERSIONS, Session};
use crate::rpc::{INVALID_PARAMS, INVALID_REQUEST, METHOD_NOT_FOUND, PARSE_ERROR};
use crate::tools::TOOLS;

use super::FakeWindow;

#[test]
fn initialize_echoes_supported_version_and_records_client() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[]);
    let init = json!({
        "jsonrpc": "2.0",
        "id": "init-1",
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "claude-code", "version": "1.2.3" }
        }
    });
    let reply = session.answer(&init.to_string(), &mut win).unwrap();
    assert_eq!(reply["id"], "init-1");
    assert_eq!(reply["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(reply["result"]["serverInfo"]["name"], "tinyeditor");
    assert!(reply["result"]["capabilities"]["tools"].is_object());
    assert!(
        reply["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("open")
    );

    let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert!(session.answer(&note.to_string(), &mut win).is_none());

    let ctx = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "context" } });
    session.answer(&ctx.to_string(), &mut win).unwrap();
    assert_eq!(
        win.calls,
        vec![("context".to_owned(), Some("claude-code".to_owned()))]
    );
}

#[test]
fn initialize_offers_latest_when_client_version_is_unknown() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[]);
    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "protocolVersion": "1999-01-01", "clientInfo": { "name": "old" } }
    });
    let reply = session.answer(&init.to_string(), &mut win).unwrap();
    assert_eq!(reply["result"]["protocolVersion"], SUPPORTED_VERSIONS[0]);
}

#[test]
fn tools_list_exposes_all_ten_tools_with_schemas_and_annotations() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[]);
    let req = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let reply = session.answer(&req.to_string(), &mut win).unwrap();
    let tools = reply["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    let expected: Vec<&str> = TOOLS.iter().map(|t| t.name).collect();
    assert_eq!(TOOLS.len(), 10);
    assert_eq!(names, expected);
    for tool in tools {
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert!(tool["description"].as_str().is_some_and(|d| !d.is_empty()));
        assert!(tool["annotations"]["readOnlyHint"].is_boolean());
        assert!(tool["annotations"]["destructiveHint"].is_boolean());
        assert!(tool["annotations"]["openWorldHint"].is_boolean());
    }
    let wasm = tools.iter().find(|t| t["name"] == "wasm_eval").unwrap();
    assert_eq!(wasm["annotations"]["readOnlyHint"], true);
    assert_eq!(wasm["annotations"]["destructiveHint"], false);
    assert_eq!(wasm["annotations"]["openWorldHint"], false);
}

#[test]
fn rpc_rejects_bad_json_missing_version_unknown_method_and_scalar_params() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[]);

    let parse_err = session.answer("{not json", &mut win).unwrap();
    assert_eq!(parse_err["error"]["code"], PARSE_ERROR);
    assert_eq!(parse_err["id"], Value::Null);

    let batch_err = session
        .answer(r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#, &mut win)
        .unwrap();
    assert_eq!(batch_err["error"]["code"], INVALID_REQUEST);

    let bad_ver = session
        .answer(r#"{"jsonrpc":"1.0","id":7,"method":"ping"}"#, &mut win)
        .unwrap();
    assert_eq!(bad_ver["error"]["code"], INVALID_REQUEST);
    assert_eq!(bad_ver["id"], 7);

    let no_method = session
        .answer(r#"{"jsonrpc":"2.0","id":8,"method":"nope"}"#, &mut win)
        .unwrap();
    assert_eq!(no_method["error"]["code"], METHOD_NOT_FOUND);

    let bad_params = session
        .answer(
            r#"{"jsonrpc":"2.0","id":9,"method":"ping","params":[1]}"#,
            &mut win,
        )
        .unwrap();
    assert_eq!(bad_params["error"]["code"], INVALID_PARAMS);

    let ping = session
        .answer(r#"{"jsonrpc":"2.0","id":10,"method":"ping"}"#, &mut win)
        .unwrap();
    assert_eq!(ping["result"], json!({}));
}
