//! Tests for MCP `ask` tool schema/execution and JSON-RPC 2.0 response envelope mutual exclusion.

use serde_json::{Value, json};

use crate::mcp::Session;
use crate::rpc::{INVALID_PARAMS, INVALID_REQUEST, Incoming, parse};

use super::{FakeWindow, call_tool, result_texts};

#[test]
fn rpc_parse_rejects_dual_result_and_error_response_envelopes() {
    let ok = parse(r#"{"jsonrpc":"2.0","id":1,"result":{"ok":true}}"#);
    assert!(matches!(ok, Incoming::Response(_)));

    let err = parse(r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32603,"message":"fail"}}"#);
    assert!(matches!(err, Incoming::Response(_)));

    let dual = parse(
        r#"{"jsonrpc":"2.0","id":42,"result":{"ok":true},"error":{"code":-32603,"message":"ambiguous"}}"#,
    );
    let Incoming::Invalid { id, error } = dual else {
        panic!("expected Invalid for dual result+error JSON-RPC response, got {dual:?}");
    };
    assert_eq!(id, json!(42));
    assert_eq!(error.code, INVALID_REQUEST);
    assert!(error.message.contains("never both"));
}

#[test]
fn mcp_ask_validates_array_bounds_unique_ids_and_returns_structured_choice_or_cancelled() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[]);
    win.answer_button = Some("opt_a".to_owned());

    let too_few = call_tool(
        &mut session,
        &mut win,
        json!({
            "name": "ask",
            "arguments": {
                "question": "Pick one",
                "options": [{ "id": "only", "label": "Only one" }]
            }
        }),
    );
    assert_eq!(too_few["error"]["code"], INVALID_PARAMS);
    assert!(
        too_few["error"]["message"]
            .as_str()
            .unwrap()
            .contains("at least 2")
    );

    let dup_ids = call_tool(
        &mut session,
        &mut win,
        json!({
            "name": "ask",
            "arguments": {
                "question": "Pick one",
                "options": [
                    { "id": "same", "label": "First" },
                    { "id": "same", "label": "Second" }
                ]
            }
        }),
    );
    assert_eq!(dup_ids["result"]["isError"], true);

    let reserved = call_tool(
        &mut session,
        &mut win,
        json!({
            "name": "ask",
            "arguments": {
                "question": "Pick one",
                "options": [
                    { "id": "cancelled", "label": "Cancel" },
                    { "id": "ok", "label": "OK" }
                ]
            }
        }),
    );
    assert_eq!(reserved["result"]["isError"], true);

    let answered = call_tool(
        &mut session,
        &mut win,
        json!({
            "name": "ask",
            "arguments": {
                "title": "Architecture",
                "question": "Which transport should we wire?",
                "options": [
                    { "id": "opt_a", "label": "Unix socket (Recommended)", "description": "0700 local IPC" },
                    { "id": "opt_b", "label": "Loopback TCP" }
                ]
            }
        }),
    );
    assert_eq!(answered["result"]["isError"], false);
    let payload: Value = serde_json::from_str(&result_texts(&answered)[0]).unwrap();
    assert_eq!(payload["status"], "answered");
    assert_eq!(payload["selectedId"], "opt_a");
    assert_eq!(payload["selectedLabel"], "Unix socket (Recommended)");

    win.answer_button = None;
    let dismissed = call_tool(
        &mut session,
        &mut win,
        json!({
            "name": "ask",
            "arguments": {
                "question": "Which transport?",
                "options": [
                    { "id": "opt_a", "label": "Unix socket" },
                    { "id": "opt_b", "label": "Loopback TCP" }
                ]
            }
        }),
    );
    let cancel_payload: Value = serde_json::from_str(&result_texts(&dismissed)[0]).unwrap();
    assert_eq!(cancel_payload["status"], "cancelled");
    assert!(cancel_payload["selectedId"].is_null());
}

#[test]
fn mcp_ask_supports_unbounded_workspace_option_sets_without_rigid_caps() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[]);
    win.answer_button = Some("c7".to_owned());
    let eight = call_tool(
        &mut session,
        &mut win,
        json!({
            "name": "ask",
            "arguments": {
                "question": "Pick target crate?",
                "options": (0..8).map(|i| json!({"id": format!("c{i}"), "label": format!("Crate {i}")})).collect::<Vec<_>>()
            }
        }),
    );
    let eight_payload: Value = serde_json::from_str(&result_texts(&eight)[0]).unwrap();
    assert_eq!(eight_payload["selectedId"], "c7");
}

#[test]
fn mcp_negotiates_2025_11_25_answers_optional_probes_and_scopes_result_type_to_modern() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[]);

    for ver in ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"] {
        let init = session
            .answer(
                &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":ver,"capabilities":{}}})
                    .to_string(),
                &mut win,
            )
            .unwrap();
        assert_eq!(init["result"]["protocolVersion"], ver);
    }

    for (method, params, key) in [
        ("resources/list", json!({}), Some("resources")),
        ("prompts/list", json!({}), Some("prompts")),
        ("logging/setLevel", json!({"level":"info"}), None),
    ] {
        let reply = session
            .answer(
                &json!({"jsonrpc":"2.0","id":2,"method":method,"params":params}).to_string(),
                &mut win,
            )
            .unwrap();
        assert!(
            reply.get("error").is_none(),
            "method {method} failed: {reply}"
        );
        if let Some(k) = key {
            assert!(reply["result"][k].is_array());
        }
    }

    let list = session
        .answer(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#,
            &mut win,
        )
        .unwrap();
    assert!(list["result"].get("resultType").is_none());
    let read_tool = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "read")
        .unwrap();
    assert_eq!(read_tool["annotations"]["idempotentHint"], true);

    let legacy_call = call_tool(&mut session, &mut win, json!({ "name": "context" }));
    assert!(legacy_call["result"].get("resultType").is_none());
}
