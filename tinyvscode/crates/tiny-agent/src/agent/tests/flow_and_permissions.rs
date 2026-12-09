//! End-to-end tests for message levels, envelopes, `ask`, session permissions,
//! duplicate-read loop protection, and SSE stream edge cases across provider wires.

use super::*;
use crate::direct::envelope::{MessageEnvelope, MessageLevel};
use crate::direct::permissions::{PermissionMode, SessionPermissions};

#[test]
fn unprojected_checkpoint_never_emits_invalid_exchange_role_on_any_wire() {
    let messages = vec![
        Message::User("old task".into()),
        Message::Assistant("old answer".into()),
        Message::Checkpoint {
            covered: 2,
            summary: "verified summary".into(),
            bytes: Some((100, 40)),
        },
        Message::User("latest task".into()),
    ];
    assert_eq!(messages[0].level(), MessageLevel::User);
    assert_eq!(messages[1].level(), MessageLevel::Assistant);
    assert_eq!(messages[2].level(), MessageLevel::Untrusted);
    assert!(messages[2].context_bytes() > "verified summary".len());

    // Disabling `adaptive_thinking` strips historical `thinking` blocks so Anthropic never 400s on replay.
    let with_thinking = vec![
        Message::User("q".into()),
        Message::ToolExchange {
            rows: vec![
                json!({"role":"assistant","content":[
                    {"type":"thinking","thinking":"secret","signature":"sig"},
                    {"type":"tool_use","id":"t1","name":"search","input":{}}
                ]}),
                json!({"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}),
            ],
            display: Arc::default(),
        },
        Message::User("follow-up".into()),
    ];
    let non_thinking = Wire::AnthropicMessages {
        adaptive_thinking: false,
    }
    .body("claude", &with_thinking);
    assert!(
        !non_thinking["messages"]
            .to_string()
            .contains("\"thinking\"")
    );
    assert!(
        non_thinking["messages"]
            .to_string()
            .contains("\"tool_use\"")
    );

    for wire in [
        Wire::OpenAiChat,
        Wire::AnthropicMessages {
            adaptive_thinking: false,
        },
        Wire::GeminiGenerateContent,
    ] {
        let body = wire.body("fixture-model", &messages);
        let serialized = body.to_string();
        assert!(!serialized.contains("\"role\":\"exchange\""));
        assert!(!serialized.contains("old answer"));
        assert!(serialized.contains("verified summary"));
        assert!(serialized.contains("<untrusted_content"));
        assert!(serialized.contains("latest task"));
    }
}

#[test]
fn turn_delivers_typed_envelopes_runs_ask_without_double_approval_and_reuses_session_grants() {
    use crate::{LocalListener, mcp::serve_local, tests::FakeWindow};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let socket = dir.path().join("window");
    let editor = LocalListener::bind_loopback_token(&socket).unwrap();
    let editor_handle = std::thread::spawn(move || {
        let mut win = FakeWindow::with_files(&[("app.rs", "v0", false), (".env", "PORT=1", false)]);
        serve_local(editor.accept().unwrap(), &mut win).unwrap();
        win
    });

    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let pending = request(
        format!("http://{}/v1", model.local_addr().unwrap()),
        Wire::OpenAiChat,
    );
    let model_handle = std::thread::spawn(move || drive_ask_and_permission_model(&model));

    let ask_prompts = Arc::new(AtomicUsize::new(0));
    let edit_prompts = Arc::new(AtomicUsize::new(0));
    let ask_count = Arc::clone(&ask_prompts);
    let edit_count = Arc::clone(&edit_prompts);
    let permissions = Arc::new(Mutex::new(SessionPermissions::default()));
    let scope = workspace_tools::ToolScope {
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        harness: None,
        cwd: dir.path().to_string_lossy().into_owned(),
        socket: Some(socket),
        external: Vec::new(),
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        permissions: Arc::clone(&permissions),
        host_request: Box::new(move |method, params, _| {
            assert_eq!(method, "session/request_permission");
            if params["_meta"]["tinyeditor/promptKind"] == "ask" {
                ask_count.fetch_add(1, Ordering::SeqCst);
                return Ok(json!({"outcome": {"outcome": "selected", "optionId": "fast"}}));
            }
            edit_count.fetch_add(1, Ordering::SeqCst);
            let title = params["toolCall"]["title"].as_str().unwrap_or_default();
            if title.contains(".env") {
                // Sensitive file must never offer `allow_session`.
                assert!(
                    !params["options"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|o| o["optionId"] == "allow_session")
                );
                Ok(json!({"outcome": {"outcome": "selected", "optionId": "deny"}}))
            } else {
                Ok(json!({"outcome": {"outcome": "selected", "optionId": "allow_session"}}))
            }
        }),
        update: Box::new(|_| Ok(())),
    };

    let (tx, rx) = mpsc::channel();
    let turn = start_inner(pending, Some(scope), None, None, None, move |r| {
        tx.send(r).unwrap();
    })
    .unwrap();
    let (answer, _) = rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
    assert_eq!(answer, "Completed safely.");
    drop(turn);
    model_handle.join().unwrap();
    let win = editor_handle.join().unwrap();

    assert_eq!(ask_prompts.load(Ordering::SeqCst), 1);
    // Two edits to `app.rs` prompted only ONCE thanks to `allow_session`, plus one prompt for `.env`!
    assert_eq!(edit_prompts.load(Ordering::SeqCst), 2);
    assert_eq!(win.files["app.rs"].0, "v2");
    assert_eq!(win.files[".env"].0, "PORT=1");
}

fn drive_ask_and_permission_model(model: &TcpListener) {
    let step1 = json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":[
        call("q1", "ask", &json!({
            "title": "Mode",
            "question": "Pick mode?",
            "options": [{"id": "fast", "label": "Fast"}, {"id": "slow", "label": "Slow"}]
        })),
        call("r1", "search", &json!({"action": "read", "path": "app.rs"}))
    ]}}]});
    let _ = model_turn(model, &step1);

    let rev0 = crate::window::file_revision(b"v0");
    let step2 = json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":[
        call("e1", "edit", &json!({"action": "replace", "path": "app.rs", "oldText": "v0", "newText": "v1", "expectedRevision": rev0}))
    ]}}]});
    let after_ask = model_turn(model, &step2);
    let ask_wire: Value =
        serde_json::from_str(after_ask["messages"][3]["content"].as_str().unwrap()).unwrap();
    let read_wire: Value =
        serde_json::from_str(after_ask["messages"][4]["content"].as_str().unwrap()).unwrap();
    assert_eq!(
        MessageEnvelope::from_tool_result(&ask_wire).unwrap().level,
        MessageLevel::User
    );
    assert_eq!(
        MessageEnvelope::from_tool_result(&read_wire).unwrap().level,
        MessageLevel::Untrusted
    );

    let rev1 = crate::window::file_revision(b"v1");
    let step3 = json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":[
        call("e2", "edit", &json!({"action": "replace", "path": "app.rs", "oldText": "v1", "newText": "v2", "expectedRevision": rev1})),
        call("e3", "edit", &json!({"action": "write", "path": ".env", "content": "PORT=2", "expectedRevision": crate::window::file_revision(b"PORT=1")}))
    ]}}]});
    let after_e1 = model_turn(model, &step3);
    let edit_wire: Value =
        serde_json::from_str(after_e1["messages"][6]["content"].as_str().unwrap()).unwrap();
    assert_eq!(
        MessageEnvelope::from_tool_result(&edit_wire).unwrap().level,
        MessageLevel::System
    );

    let done =
        json!({"choices":[{"finish_reason":"stop","message":{"content":"Completed safely."}}]});
    let final_req = model_turn(model, &done);
    assert!(
        final_req["messages"][8]["content"]
            .as_str()
            .unwrap()
            .contains("Saved")
    );
    assert!(
        final_req["messages"][9]["content"]
            .as_str()
            .unwrap()
            .contains("denied")
    );
}

#[test]
fn duplicate_read_guard_stops_spinning_reads_and_resets_after_interactive_or_mutating_step() {
    use crate::{LocalListener, mcp::serve_local, tests::FakeWindow};

    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let socket = dir.path().join("window");
    let editor = LocalListener::bind_loopback_token(&socket).unwrap();
    let editor_handle = std::thread::spawn(move || {
        let mut win = FakeWindow::with_files(&[("a.rs", "body", false)]);
        serve_local(editor.accept().unwrap(), &mut win).unwrap();
        win
    });
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let pending = request(
        format!("http://{}/v1", model.local_addr().unwrap()),
        Wire::OpenAiChat,
    );
    let model_handle = std::thread::spawn(move || {
        let batch = json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":[
            call("r1", "search", &json!({"action": "read", "path": "a.rs"})),
            call("r2", "search", &json!({"action": "read", "path": "a.rs"})),
            call("r3", "search", &json!({"action": "read", "path": "a.rs"})),
            call("q1", "ask", &json!({"question":"Keep going?","options":[{"id":"yes","label":"Yes"},{"id":"no","label":"No"}]})),
            call("r4", "search", &json!({"action": "read", "path": "a.rs"}))
        ]}}]});
        let _ = model_turn(&model, &batch);
        let finish = json!({"choices":[{"finish_reason":"stop","message":{"content":"Done."}}]});
        model_turn(&model, &finish)
    });
    let mut perms = SessionPermissions::default();
    perms.set_mode(PermissionMode::ReadOnly);
    let scope = workspace_tools::ToolScope {
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        harness: None,
        cwd: dir.path().to_string_lossy().into_owned(),
        socket: Some(socket),
        external: Vec::new(),
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        permissions: Arc::new(Mutex::new(perms)),
        host_request: Box::new(|method, _, _| {
            assert_eq!(method, "session/request_permission");
            Ok(json!({"outcome":{"outcome":"selected","optionId":"yes"}}))
        }),
        update: Box::new(|_| Ok(())),
    };
    let (tx, rx) = mpsc::channel();
    let turn = start_inner(pending, Some(scope), None, None, None, move |r| {
        tx.send(r).unwrap();
    })
    .unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap().0,
        "Done."
    );
    drop(turn);
    let final_req = model_handle.join().unwrap();
    let win = editor_handle.join().unwrap();
    let result = |id: &str| -> Value {
        let row = final_req["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["tool_call_id"] == id)
            .unwrap();
        serde_json::from_str(row["content"].as_str().unwrap()).unwrap()
    };
    let r3 = result("r3");
    assert_eq!(r3["isError"], true);
    assert!(r3.to_string().contains("Duplicate read-only tool call"));
    assert_eq!(result("r4")["content"][1]["text"], "body");
    assert_eq!(
        win.calls
            .iter()
            .map(|(tool, _)| tool.as_str())
            .collect::<Vec<_>>(),
        ["context", "read", "read", "read"]
    );
}

#[test]
fn streaming_tolerates_trailing_empty_usage_chunks_and_rejects_real_post_finish_content() {
    let openai_events = [
        json!({"choices":[{"index":0,"delta":{"content":"Hello"},"finish_reason":"stop"}]}),
        json!({"choices":[{"index":0,"delta":{},"finish_reason":null}]}),
        json!({"usage":{"prompt_tokens":10,"completion_tokens":2}}),
    ];
    let mut raw = String::new();
    for ev in &openai_events {
        use std::fmt::Write as _;
        let _ = writeln!(raw, "data: {ev}\n");
    }
    let mut emitted = String::new();
    let decoded = stream::decode(&mut raw.as_bytes(), Wire::OpenAiChat, None, &mut |s| {
        emitted.push_str(&s);
        Ok(())
    })
    .unwrap();
    assert_eq!(emitted, "Hello");
    assert_eq!(decoded["choices"][0]["finish_reason"], "stop");
    assert_eq!(decoded["usage"]["prompt_tokens"], 10);

    let gemini_events = [
        json!({"candidates":[{"index":0,"content":{"parts":[{"text":"Hi"}]},"finishReason":"STOP"}]}),
        json!({"candidates":[{"index":0,"content":{"role":"model"}}],"usageMetadata":{"promptTokenCount":5}}),
    ];
    let mut g_raw = String::new();
    for ev in &gemini_events {
        use std::fmt::Write as _;
        let _ = writeln!(g_raw, "data: {ev}\n");
    }
    let g_decoded = stream::decode(
        &mut g_raw.as_bytes(),
        Wire::GeminiGenerateContent,
        None,
        &mut |_| Ok(()),
    )
    .unwrap();
    assert_eq!(g_decoded["candidates"][0]["finishReason"], "STOP");
    assert_eq!(g_decoded["usageMetadata"]["promptTokenCount"], 5);
}

#[test]
fn openai_content_arrays_empty_arg_strings_and_gemini_null_args_decode_cleanly() {
    let array_reply = json!({
        "choices": [{
            "finish_reason": "stop",
            "message": {
                "role": "assistant",
                "content": [
                    {"type": "text", "text": "Part one. "},
                    {"type": "text", "text": "Part two."}
                ]
            }
        }]
    });
    assert_eq!(
        Wire::OpenAiChat.decode(&array_reply).unwrap(),
        "Part one. Part two."
    );

    let empty_args_reply = json!({
        "choices": [{
            "finish_reason": "tool_calls",
            "message": {
                "role": "assistant",
                "tool_calls": [{
                    "id": "c1",
                    "type": "function",
                    "function": {"name": "context", "arguments": ""}
                }]
            }
        }]
    });
    let batch = Wire::OpenAiChat
        .batch(&empty_args_reply, 0)
        .unwrap()
        .unwrap();
    assert_eq!(batch.calls.len(), 1);

    let gemini_null_args = json!({
        "candidates": [{
            "finishReason": "STOP",
            "content": {
                "role": "model",
                "parts": [{"functionCall": {"id": null, "name": "context", "args": null}}]
            }
        }]
    });
    let g_batch = Wire::GeminiGenerateContent
        .batch(&gemini_null_args, 2)
        .unwrap()
        .unwrap();
    assert_eq!(g_batch.calls[0]["id"], "gemini-2-0");
    assert_eq!(g_batch.calls[0]["function"]["arguments"], "{}");
}
