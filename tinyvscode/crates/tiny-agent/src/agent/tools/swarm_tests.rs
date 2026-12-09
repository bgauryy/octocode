use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::direct::{HarnessConfig, TurnOptions, Wire};
use crate::rpc;

fn temp_ws() -> tempfile::TempDir {
    let parent =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-swarm-tests");
    std::fs::create_dir_all(&parent).unwrap();
    tempfile::tempdir_in(parent).unwrap()
}

fn read_http_json(stream: &mut std::net::TcpStream) -> Value {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
            len = v.trim().parse().unwrap();
        }
    }
    let mut buf = vec![0; len];
    reader.read_exact(&mut buf).unwrap();
    serde_json::from_slice(&buf).unwrap()
}

fn write_http_json(stream: &mut std::net::TcpStream, payload: &Value) {
    let body = payload.to_string();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
}

fn spawn_editor_mock(root: &Path) -> PathBuf {
    let sock_path = root.join("editor.sock");
    let ws_listener = crate::LocalListener::bind_loopback_token(&sock_path).unwrap();
    let host_root = root.to_string_lossy().into_owned();
    let _ = std::thread::spawn(move || {
        while let Ok(stream) = ws_listener.accept() {
            let root_copy = host_root.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(stream);
                while let Ok(Some(line)) = rpc::read_line(&mut r) {
                    let frame: Value = serde_json::from_str(&line).unwrap();
                    let method = frame["method"].as_str().unwrap_or("");
                    let res = if method == "tools/list" {
                        json!({"tools": []})
                    } else if frame["params"]["name"] == "context" {
                        json!({"content":[{"type":"text","text":json!({"restricted":false,"root":root_copy}).to_string()}]})
                    } else if frame["params"]["name"] == "read" {
                        json!({"content":[
                            {"type":"text","text":json!({"path":"src/lib.rs","line":1,"lines":1,"totalLines":1,"revision":"1:1"}).to_string()},
                            {"type":"text","text":"pub fn entry() -> bool { true }\n"}
                        ]})
                    } else {
                        panic!("unexpected workspace call from read-only swarm worker: {frame}");
                    };
                    let _ =
                        rpc::write_message(r.get_mut(), &rpc::response(frame["id"].clone(), res));
                }
            });
        }
    });
    sock_path
}

fn spawn_llm_mock() -> (String, std::thread::JoinHandle<()>) {
    let llm_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}/v1", llm_listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        for _ in 0..3 {
            let (mut s, _) = llm_listener.accept().unwrap();
            let req_body = read_http_json(&mut s);
            let msgs = req_body["messages"].to_string();
            assert!(msgs.contains("Plan & Boundaries:"));
            assert!(msgs.contains("KPIs (report met/unmet + metric for each):"));
            assert!(msgs.contains("References (verify 1-based path:line):"));

            let has_tool_reply = req_body["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["role"] == "tool");

            if msgs.contains("Role: context-auditor") {
                write_http_json(
                    &mut s,
                    &json!({
                        "choices": [{"finish_reason": "stop", "message": {"content": "BLUF: ok. KPI 1: met (src/lib.rs:1)."}}],
                        "usage": {"prompt_tokens": 50, "completion_tokens": 12, "prompt_tokens_details": {"cached_tokens": 40}}
                    }),
                );
            } else if !has_tool_reply {
                write_http_json(
                    &mut s,
                    &json!({
                        "choices": [{
                            "finish_reason": "tool_calls",
                            "message": {
                                "role": "assistant",
                                "tool_calls": [
                                    {"id": "c1", "type": "function", "function": {"name": "search", "arguments": "{\"action\":\"read\",\"path\":\"src/lib.rs\"}"}},
                                    {"id": "c2", "type": "function", "function": {"name": "edit", "arguments": "{\"action\":\"write\",\"path\":\"src/lib.rs\",\"content\":\"bad\"}"}}
                                ]
                            }
                        }],
                        "usage": {"prompt_tokens": 60, "completion_tokens": 15, "prompt_tokens_details": {"cached_tokens": 45}}
                    }),
                );
            } else {
                assert!(msgs.contains("disallowed in read-only swarm workers"));
                assert!(msgs.contains("pub fn entry()"));
                write_http_json(
                    &mut s,
                    &json!({
                        "choices": [{"finish_reason": "stop", "message": {"content": "BLUF: verified entry(). KPI 1: met (1/1 symbol at src/lib.rs:1)."}}],
                        "usage": {"prompt_tokens": 80, "completion_tokens": 18, "prompt_tokens_details": {"cached_tokens": 60}}
                    }),
                );
            }
        }
    });
    (base_url, handle)
}

#[test]
fn swarm_enforces_plan_goals_kpis_references_runs_parallel_workers_blocks_writes_and_merges_usage()
{
    assert!(
        validate_args(
            &json!({"workers": [{"plan": "p", "goals": "g", "kpis": [], "references": ["a.rs:1"]}]}),
            None
        )
        .is_err()
    );
    assert!(
        validate_args(
            &json!({"workers": [{"plan": "p", "goals": "g", "kpis": ["k1"], "references": ["a.rs:1"]}]}),
            Some("g")
        )
        .is_err()
    );

    let dir = temp_ws();
    let root = dir.path().canonicalize().unwrap();
    let sock_path = spawn_editor_mock(&root);
    let (base_url, llm_server) = spawn_llm_mock();

    let scope = ToolScope {
        client_name: "Tiny Agent · lead".into(),
        selected_skill: None,
        harness: Some(Arc::new(HarnessConfig {
            http_servers: vec![],
            default_model: "fixture".into(),
            models: vec!["fixture".into()],
            personal_home: root.clone(),
            anthropic_cache_one_hour: false,
        })),
        cwd: root.to_string_lossy().into_owned(),
        socket: Some(sock_path),
        external: vec![],
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: true,
        permissions: Arc::default(),
        host_request: Box::new(|_, _, _| bail!("unexpected host_request")),
        update: Box::new(|_| Ok(())),
    };
    let req = Request {
        options: TurnOptions::default(),
        wire: Wire::OpenAiChat,
        base_url,
        model: "fixture".into(),
        secret: Some("SUPER_SECRET".into()),
        messages: vec![Message::User("Coordinate audit".into())],
    };
    let state = Mutex::new(State::default());
    let mut conn = None;

    let args = json!({
        "workers": [
            {
                "id": "w-ctx",
                "role": "context-auditor",
                "mode": "context",
                "plan": "Inspect supplied brief only; do not mutate.",
                "goals": "Check brief structure",
                "kpis": ["Confirm 1-based ref present"],
                "references": ["src/lib.rs:1"]
            },
            {
                "id": "w-res",
                "role": "code-verifier",
                "mode": "research",
                "plan": "Read src/lib.rs:1 and verify entry signature; no writes.",
                "goals": "Confirm entry() return type",
                "kpis": ["Cite exact line and return type"],
                "references": ["src/lib.rs:1"]
            }
        ]
    });

    let res = execute(&scope, &mut conn, &args, &req, &state).unwrap();
    llm_server.join().unwrap();
    let body: Value = serde_json::from_str(res["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body["total"], 2);
    assert_eq!(body["completed"], 2);
    assert_eq!(body["workers"][0]["id"], "w-ctx");
    assert_eq!(body["workers"][1]["id"], "w-res");
    assert_eq!(body["workers"][1]["rounds"], 2);

    let usage = state.lock().unwrap().cache.clone();
    assert_eq!(usage.responses, Some(3));
    assert_eq!(usage.input.tokens, Some(190));
    assert_eq!(usage.output.tokens, Some(45));
    assert_eq!(usage.cache_read.tokens, Some(145));
}
