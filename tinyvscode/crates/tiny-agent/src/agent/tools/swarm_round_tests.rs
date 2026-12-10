//! A swarm worker that spends its round budget still returns what it found.
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::tests::{read_http_json, spawn_editor_mock, temp_ws, write_http_json};
use super::*;
use crate::direct::{HarnessConfig, Message, TurnOptions, Wire};

#[test]
fn a_research_worker_that_spends_its_rounds_returns_its_partial_finding() {
    let dir = temp_ws();
    let root = dir.path().canonicalize().unwrap();
    let sock_path = spawn_editor_mock(&root);
    let llm = TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}/v1", llm.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let mut final_notice = false;
        for round in 0..6 {
            let (mut s, _) = llm.accept().unwrap();
            let body = read_http_json(&mut s);
            final_notice = body.to_string().contains("harness:swarm_round_budget");
            assert_eq!(
                final_notice,
                round == 5,
                "only the last request is told to close"
            );
            let args = json!({"action": "read", "path": "src/lib.rs", "line": round + 1});
            write_http_json(
                &mut s,
                &json!({"choices": [{"finish_reason": "tool_calls", "message": {
                    "role": "assistant",
                    "content": format!("Checked {round} of 6."),
                    "tool_calls": [{"id": format!("c{round}"), "type": "function",
                        "function": {"name": "search", "arguments": args.to_string()}}]
                }}]}),
            );
        }
        final_notice
    });
    let frames = Arc::new(Mutex::new(Vec::<Value>::new()));
    let sink = Arc::clone(&frames);
    let mut scope = ToolScope {
        client_name: "Tiny Agent · lead".into(),
        selected_skill: None,
        harness: Some(Arc::new(HarnessConfig {
            default_model: "fixture".into(),
            models: vec!["fixture".into()],
            personal_home: root.clone(),
            ..HarnessConfig::default()
        })),
        cwd: root.to_string_lossy().into_owned(),
        socket: Some(sock_path),
        external: vec![],
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        permissions: Arc::default(),
        host_request: Box::new(|_, _, _| bail!("unexpected host_request")),
        update: Box::new(move |u| {
            sink.lock().unwrap().push(u);
            Ok(())
        }),
    };
    let req = Request {
        options: TurnOptions::default(),
        wire: Wire::OpenAiChat,
        base_url,
        model: "fixture".into(),
        secret: None,
        messages: vec![Message::User("Audit entry".into())],
    };
    let args = json!({"workers": [{
        "id": "w-long", "mode": "research", "plan": "Read src/lib.rs line by line",
        "goals": "Verify entry()", "kpis": ["entry() located"], "references": ["src/lib.rs:1"]
    }]});
    let state = Mutex::new(State::default());
    let res = execute(&mut scope, &mut None, "swarm-1", &args, &req, &state).unwrap();
    assert!(server.join().unwrap());
    let parsed: Value = serde_json::from_str(res["content"][0]["text"].as_str().unwrap()).unwrap();
    let worker = &parsed["workers"][0];
    assert_eq!(worker["status"], "incomplete", "{worker}");
    assert_eq!(worker["rounds"], 6);
    assert_eq!(worker["result"], "Checked 5 of 6.");
    // Live rows: the call's card saw the worker run, act, and settle, never journaled as done.
    let frames = frames.lock().unwrap();
    let rows: Vec<&Value> = frames
        .iter()
        .inspect(|f| {
            assert_eq!(f["toolCallId"], "swarm-1");
            assert_eq!(f["status"], "in_progress");
        })
        .map(|f| &f["_meta"][progress::META]["workers"][0])
        .collect();
    let last = rows.last().unwrap();
    assert_eq!(last["status"], "incomplete");
    assert_eq!(last["id"], "w-long");
    assert_eq!(last["mode"], "research");
    assert_eq!(last["rounds"], 6);
    assert_eq!(last["lastAction"], "search src/lib.rs");
}

#[test]
fn the_board_reports_each_worker_from_queued_to_settled_in_call_order() {
    let (ping, pings) = std::sync::mpsc::channel();
    let board = progress::Board::new(
        vec![
            ("a".into(), "auditor".into(), "research".into()),
            ("b".into(), "fixer".into(), "worktree".into()),
        ],
        ping,
    );
    board.start(0);
    board.step(0, 2, "search src/lib.rs\nignored control");
    board.start(1);
    board.finish(1, &json!({"status": "failed"}));
    board.finish(0, &json!({"status": "completed", "rounds": 3}));
    assert_eq!(pings.try_iter().count(), 5, "every change wakes the relay");
    let frames = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&frames);
    let mut update: crate::direct::workspace_tools::HostUpdate = Box::new(move |f| {
        sink.lock().unwrap().push(f);
        Ok(())
    });
    progress::relay(&mut update, "call-9", &board, &pings);
    let frames = frames.lock().unwrap();
    let rows = &frames.last().unwrap()["_meta"][progress::META]["workers"];
    assert_eq!(rows[0]["id"], "a");
    assert_eq!(rows[0]["status"], "completed");
    assert_eq!(rows[0]["rounds"], 3);
    assert_eq!(rows[0]["lastAction"], "search src/lib.rsignored control");
    assert_eq!(rows[1]["status"], "failed");
    assert_eq!(rows[1]["mode"], "worktree");
}
