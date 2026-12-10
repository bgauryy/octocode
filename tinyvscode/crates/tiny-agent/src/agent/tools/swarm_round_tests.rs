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
    assert_eq!(
        frames.last().unwrap()["sessionUpdate"],
        "_tinyeditor/turn_usage",
        "the turn's usage follows the final rows"
    );
    assert!(worker["elapsedMs"].is_u64() && worker["model"] == "fixture");
    let rows: Vec<&Value> = frames
        .iter()
        .filter(|f| f["sessionUpdate"] == "tool_call_update")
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
    assert_eq!(
        last["lastAction"],
        "search path src/lib.rs · action read · line 5"
    );
    assert_eq!(last["toolCalls"], 5);
    assert_eq!(last["trail"].as_array().unwrap().len(), 5);
}

/// A worker (or parent) turn state that already spent one request's tokens.
fn spend(input: u64, output: u64, read: u64) -> Arc<Mutex<State>> {
    let mut usage = crate::usage::TurnUsage {
        responses: Some(1),
        ..Default::default()
    };
    usage.input.add(Some(input), true);
    usage.output.add(Some(output), true);
    usage.cache_read.add(Some(read), true);
    Arc::new(Mutex::new(State {
        cache: usage,
        ..State::default()
    }))
}

/// Cancels a turn and its workers when a test unwinds, so no parked worker holds a scope open.
struct StopAll(Arc<Mutex<State>>);

impl Drop for StopAll {
    fn drop(&mut self) {
        crate::direct::Turn(Arc::clone(&self.0)).cancel();
    }
}

#[test]
fn the_board_reports_each_worker_from_queued_to_settled_in_call_order() {
    let (ping, pings) = std::sync::mpsc::channel();
    let (a_state, b_state) = (spend(900, 40, 800), spend(100, 10, 0));
    let board = progress::Board::new(
        vec![
            (
                "a".into(),
                "auditor".into(),
                "research".into(),
                "m-fast".into(),
                Arc::clone(&a_state),
                json!({"plan":"p","goals":"g","kpis":["k"],"references":["a.rs:1"]}),
            ),
            (
                "b".into(),
                "fixer".into(),
                "worktree".into(),
                "m-big".into(),
                Arc::clone(&b_state),
                json!({"plan":"p2","goals":"g2","kpis":["k2"],"references":["b.rs:1"]}),
            ),
        ],
        ping,
    );
    board.start(0);
    for i in 0..(progress::TRAIL_LEN + 2) {
        let call = progress::Call {
            tool: "search",
            summary: format!("path src/{i}.rs\nignored control"),
            ok: i != 1,
            elapsed_ms: 7,
        };
        board.call(0, 2, &call);
    }
    board.start(1);
    board.finish(1, &json!({"status": "failed"}));
    board.finish(0, &json!({"status": "completed", "rounds": 3}));
    assert_eq!(
        pings.try_iter().count(),
        progress::TRAIL_LEN + 6,
        "every change wakes the relay"
    );
    let settled = board.snapshot(true);
    assert_eq!(
        settled["workers"][1]["brief"]["references"],
        json!(["b.rs:1"])
    );
    assert!(board.snapshot(false)["workers"][0].get("brief").is_none());
    let frames = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&frames);
    let mut update: crate::direct::workspace_tools::HostUpdate = Box::new(move |f| {
        sink.lock().unwrap().push(f);
        Ok(())
    });
    // The parent turn spent 50 input tokens itself while both workers ran.
    let parent = spend(50, 5, 0);
    parent.lock().unwrap().swarm_workers = vec![a_state, b_state];
    progress::relay(&mut update, "call-9", &board, &pings, (&parent, "m-lead"));
    let frames = frames.lock().unwrap();
    let turn = frames.last().unwrap();
    assert_eq!(turn["sessionUpdate"], "_tinyeditor/turn_usage");
    assert_eq!(turn["model"], "m-lead");
    assert_eq!(
        turn["inputTokens"], 1_050,
        "parent plus every running subagent"
    );
    assert_eq!(turn["modelRequests"], 3);
    assert_eq!(turn["activeSubagents"], 2);
    let rows = &frames[frames.len() - 2]["_meta"][progress::META]["workers"];
    assert_eq!(rows[0]["model"], "m-fast");
    assert_eq!(rows[0]["inputTokens"], 900);
    assert_eq!(rows[0]["cacheReadTokens"], 800);
    assert_eq!(rows[1]["outputTokens"], 10);
    assert_eq!(rows[0]["id"], "a");
    assert_eq!(rows[0]["status"], "completed");
    assert_eq!(rows[0]["rounds"], 3);
    assert_eq!(rows[0]["toolCalls"], progress::TRAIL_LEN + 2);
    assert!(rows[0]["startedAt"].is_u64());
    let trail = rows[0]["trail"].as_array().unwrap();
    assert_eq!(
        trail.len(),
        progress::TRAIL_LEN,
        "the trail keeps the latest calls"
    );
    assert_eq!(trail[0]["summary"], "path src/2.rs ignored control");
    assert_eq!(trail[0]["status"], "completed");
    assert_eq!(trail[0]["elapsedMs"], 7);
    let last = format!(
        "search path src/{}.rs ignored control",
        progress::TRAIL_LEN + 1
    );
    assert_eq!(rows[0]["lastAction"], last);
    assert_eq!(rows[1]["status"], "failed");
    assert_eq!(rows[1]["mode"], "worktree");
}

#[test]
fn stopping_one_worker_keeps_its_partial_result_while_the_others_finish() {
    let dir = temp_ws();
    let root = dir.path().canonicalize().unwrap();
    let sock_path = spawn_editor_mock(&root);
    let llm = TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}/v1", llm.local_addr().unwrap());
    let (blocked, held) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut parked = Vec::new();
        while let Ok((mut s, _)) = llm.accept() {
            let body = read_http_json(&mut s);
            if body.to_string().contains("Role: blocker") {
                // Never answers: only stopping the worker ends its request.
                parked.push(s);
                let _ = blocked.send(());
            } else {
                write_http_json(
                    &mut s,
                    &json!({"choices":[{"finish_reason":"stop","message":{"content":"fast done"}}]}),
                );
            }
        }
    });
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
        update: Box::new(|_| Ok(())),
    };
    let req = Request {
        options: TurnOptions::default(),
        wire: Wire::OpenAiChat,
        base_url,
        model: "fixture".into(),
        secret: None,
        messages: vec![Message::User("Audit".into())],
    };
    let brief = |id: &str, role: &str| {
        json!({"id": id, "role": role, "mode": "research", "plan": "Look", "goals": "Report",
            "kpis": ["one"], "references": ["src/lib.rs:1"]})
    };
    let args = json!({"workers": [brief("slow", "blocker"), brief("quick", "finisher")]});
    let state = Arc::new(Mutex::new(State::default()));
    let res = std::thread::scope(|s| {
        let _stop_all = StopAll(Arc::clone(&state));
        let run = s.spawn(|| execute(&mut scope, &mut None, "swarm-9", &args, &req, &state));
        held.recv_timeout(std::time::Duration::from_mins(1))
            .unwrap();
        let stop = state.lock().unwrap().swarm_stop.clone().unwrap();
        assert_eq!(stop.0, "swarm-9");
        assert!((stop.1)("nobody").is_err());
        (stop.1)("slow").unwrap();
        run.join().unwrap().unwrap()
    });
    let parsed: Value = serde_json::from_str(res["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(parsed["workers"][0]["status"], "stopped", "{parsed}");
    assert!(parsed["workers"][0].get("error").is_none());
    assert_eq!(parsed["workers"][1]["status"], "completed");
    assert_eq!(parsed["workers"][1]["result"], "fast done");
    // The settled frame (briefs included) rides beside the content for the journaled card.
    let frame = &res[FINAL_FRAME]["workers"];
    assert_eq!(frame[0]["status"], "stopped");
    assert_eq!(frame[0]["brief"]["kpis"], json!(["one"]));
    assert!(
        state.lock().unwrap().swarm_stop.is_none(),
        "the stop handle ends with the call"
    );
    assert!(
        !parsed.to_string().contains("brief"),
        "the model gets results, not the card frame"
    );
}
