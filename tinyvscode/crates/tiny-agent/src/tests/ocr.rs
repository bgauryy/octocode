//! The host-offered `ocr` tool over MCP: listed only where the window offers it, paged losslessly,
//! and always wrapped as untrusted `ocr content`.

use serde_json::{Value, json};

use crate::mcp::Session;

use super::{FakeWindow, call_tool, result_texts};

fn names(session: &mut Session, win: &mut FakeWindow) -> Vec<String> {
    let req = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let reply = session.answer(&req.to_string(), win).unwrap();
    reply["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

fn lines(n: usize) -> Vec<Value> {
    (0..n)
        .map(|i| json!({"text": format!("line {i}"), "confidence": 0.9, "box": [0.0, 0.1, 0.5, 0.05]}))
        .collect()
}

fn ocr_window(n: usize) -> FakeWindow {
    let mut win = FakeWindow::with_files(&[]);
    win.ocr_lines = Some(lines(n));
    win
}

fn body_lines(block: &str) -> Vec<Value> {
    let start = block.find('\n').unwrap() + 1;
    let end = block.find("</untrusted_content>").unwrap();
    let body: Value = serde_json::from_str(block[start..end].trim()).unwrap();
    body["lines"].as_array().unwrap().clone()
}

#[test]
fn ocr_is_listed_with_read_only_hints_only_where_the_window_offers_it() {
    let mut session = Session::default();
    let mut plain = FakeWindow::with_files(&[]);
    assert!(!names(&mut session, &mut plain).contains(&"ocr".to_owned()));

    let mut offering = ocr_window(1);
    let req = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
    let reply = session.answer(&req.to_string(), &mut offering).unwrap();
    let tool = reply["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "ocr")
        .expect("ocr listed")
        .clone();
    assert_eq!(tool["annotations"]["readOnlyHint"], true);
    assert_eq!(tool["annotations"]["idempotentHint"], true);
    assert_eq!(tool["annotations"]["destructiveHint"], false);
    assert_eq!(tool["inputSchema"]["required"], json!(["path"]));
}

#[test]
fn calling_ocr_where_it_is_not_offered_is_an_unknown_tool() {
    let mut session = Session::default();
    let mut win = FakeWindow::with_files(&[]);
    let reply = call_tool(
        &mut session,
        &mut win,
        json!({"name": "ocr", "arguments": {"path": "shot.png"}}),
    );
    let message = reply["error"]["message"].as_str().unwrap();
    assert!(message.contains("unknown tool `ocr`"), "{reply}");
    assert!(
        !message.contains(", ocr"),
        "the error lists only real tools: {message}"
    );
    assert!(win.calls.is_empty(), "the window never ran it");
}

#[test]
fn ocr_wraps_every_line_as_untrusted_ocr_content() {
    let mut session = Session::default();
    let mut win = ocr_window(2);
    let reply = call_tool(
        &mut session,
        &mut win,
        json!({"name": "ocr", "arguments": {"path": "./docs/shot.png", "languages": ["en-US"]}}),
    );
    assert_eq!(reply["result"]["isError"], false, "{reply}");
    let texts = result_texts(&reply);
    let head: Value = serde_json::from_str(&texts[0]).unwrap();
    assert_eq!(head["path"], "docs/shot.png");
    assert_eq!(head["engine"], "fake-ocr");
    assert_eq!(head["languages"], json!(["en-US"]));
    assert_eq!(head["totalLines"], 2);
    assert!(head.get("nextOffset").is_none());
    assert!(texts[1].starts_with(
        "<untrusted_content level=\"untrusted\" source=\"ocr content\" path=\"docs/shot.png\""
    ));
    assert_eq!(body_lines(&texts[1]), lines(2));
}

#[test]
fn following_next_offset_returns_every_line_exactly_once() {
    let total = 7;
    let mut session = Session::default();
    let mut win = ocr_window(total);
    let mut seen = Vec::new();
    let mut offset = Some(0_u64);
    while let Some(at) = offset {
        let reply = call_tool(
            &mut session,
            &mut win,
            json!({"name": "ocr", "arguments": {"path": "a.png", "offset": at, "limit": 3, "snapshot":"fixture"}}),
        );
        let texts = result_texts(&reply);
        let head: Value = serde_json::from_str(&texts[0]).unwrap();
        assert_eq!(head["totalLines"], total);
        seen.extend(body_lines(&texts[1]));
        offset = head["nextOffset"].as_u64();
    }
    assert_eq!(seen, lines(total));
}

#[test]
fn ocr_refuses_a_path_outside_the_workspace() {
    let mut session = Session::default();
    let mut win = ocr_window(1);
    let reply = call_tool(
        &mut session,
        &mut win,
        json!({"name": "ocr", "arguments": {"path": "../secret.png"}}),
    );
    let failed = reply["result"]["isError"] == true || reply.get("error").is_some();
    assert!(failed, "{reply}");
    assert!(win.calls.is_empty(), "the window never ran it");
}
