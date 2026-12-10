use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::direct::{HarnessConfig, Message, TurnOptions, Wire};
use crate::rpc;

pub(super) fn temp_ws() -> tempfile::TempDir {
    let parent =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-swarm-tests");
    std::fs::create_dir_all(&parent).unwrap();
    tempfile::tempdir_in(parent).unwrap()
}

pub(super) fn read_http_json(stream: &mut std::net::TcpStream) -> Value {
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

pub(super) fn write_http_json(stream: &mut std::net::TcpStream, payload: &Value) {
    let body = payload.to_string();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
}

pub(super) fn spawn_editor_mock(root: &Path) -> PathBuf {
    let sock_path = root.parent().unwrap_or(root).join(format!(
        "editor-{}.sock",
        root.file_name().and_then(|s| s.to_str()).unwrap_or("ws")
    ));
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
                assert!(msgs.contains("outside this worker's capability manifest"));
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

    let mut scope = ToolScope {
        client_name: "Tiny Agent · lead".into(),
        selected_skill: None,
        harness: Some(Arc::new(HarnessConfig {
            http_servers: vec![],
            default_model: "fixture".into(),
            models: vec!["fixture".into()],
            personal_home: root.clone(),
            anthropic_cache_one_hour: false,
            ..HarnessConfig::default()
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

    let res = execute(&mut scope, &mut conn, "swarm-1", &args, &req, &state).unwrap();
    llm_server.join().unwrap();
    let body: Value = serde_json::from_str(res["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body["total"], 2);
    assert_eq!(body["completed"], 1);
    assert_eq!(body["workers"][1]["status"], "failed");
    assert_eq!(body["workers"][1]["toolErrors"], 1);
    assert_eq!(body["workers"][0]["id"], "w-ctx");
    assert_eq!(body["workers"][1]["id"], "w-res");
    assert_eq!(body["workers"][1]["rounds"], 2);

    let usage = state.lock().unwrap().cache.clone();
    assert_eq!(usage.responses, Some(3));
    assert_eq!(usage.input.tokens, Some(190));
    assert_eq!(usage.output.tokens, Some(45));
    assert_eq!(usage.cache_read.tokens, Some(145));

    // Unconfigured model override is deterministically rejected!
    let bad_model = json!({
        "workers": [{
            "model": "unlisted-model",
            "plan": "p",
            "goals": "g",
            "kpis": ["k"],
            "references": ["src/lib.rs:1"]
        }]
    });
    assert!(execute(&mut scope, &mut conn, "swarm-1", &bad_model, &req, &state).is_err());
}

fn spawn_wt_llm_mock(rev: String) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        for step in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            let _ = read_http_json(&mut s);
            let reply = if step == 0 {
                json!({"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","tool_calls":[
                    {"id":"c1","type":"function","function":{"name":"edit","arguments":json!({"action":"replace","path":"src/lib.rs","oldText":"a - b","newText":"a + b","expectedRevision":rev}).to_string()}},
                    {"id":"c2","type":"function","function":{"name":"edit","arguments":json!({"action":"write","path":"src/extra.rs","content":"pub const OK: bool = true;\n"}).to_string()}}
                ]}}],"usage":{"prompt_tokens":80,"completion_tokens":20}})
            } else {
                json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"Patched add() and added extra.rs"}}],"usage":{"prompt_tokens":90,"completion_tokens":15}})
            };
            write_http_json(&mut s, &reply);
        }
    });
    (base_url, handle)
}

#[test]
fn swarm_worktree_mode_edits_isolated_sandbox_returns_patch_and_keeps_parent_clean() {
    use std::process::Command;
    let dir = temp_ws();
    let repo = dir.path().join("repo");
    let home = dir.path().join("home");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let orig = "pub fn add(a: i32, b: i32) -> i32 {\n    a - b\n}\n";
    std::fs::write(repo.join("src/lib.rs"), orig).unwrap();
    for args in [
        &["init"][..],
        &["config", "user.email", "t@t.local"],
        &["config", "user.name", "t"],
        &["add", "."],
        &["commit", "-m", "init"],
    ] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&repo)
                .status()
                .unwrap()
                .success()
        );
    }
    let (base_url, mock) = spawn_wt_llm_mock(crate::window::file_revision(orig.as_bytes()));
    let repo = repo.canonicalize().unwrap();
    let home = home.canonicalize().unwrap();
    let sock_path = spawn_editor_mock(&repo);
    let perms = Arc::new(Mutex::new(SessionPermissions::default()));
    let mut scope = ToolScope {
        client_name: "Tiny Agent".into(),
        selected_skill: None,
        harness: Some(Arc::new(HarnessConfig {
            default_model: "fixture".into(),
            models: vec!["fixture".into()],
            personal_home: home.clone(),
            ..HarnessConfig::default()
        })),
        cwd: repo.to_string_lossy().into_owned(),
        socket: Some(sock_path),
        external: vec![],
        hot_mcp: std::collections::BTreeMap::new(),
        can_bash: false,
        permissions: perms.clone(),
        host_request: Box::new(|_, _, _| bail!("unexpected prompt for an agent session")),
        update: Box::new(|_| Ok(())),
    };
    let req = Request {
        options: TurnOptions::default(),
        wire: Wire::OpenAiChat,
        base_url,
        model: "fixture".into(),
        secret: None,
        messages: vec![Message::User("Fix add in worktree".into())],
    };
    let state = Mutex::new(State::default());
    let mut conn = None;
    let wt_args = json!({
        "workers": [{
            "id": "wt-fix",
            "mode": "worktree",
            "plan": "Fix add() in src/lib.rs and add src/extra.rs",
            "goals": "Return clean patch",
            "kpis": ["Parent untouched", "Patch has both files"],
            "references": ["src/lib.rs:1"]
        }]
    });
    let res = execute(&mut scope, &mut conn, "swarm-1", &wt_args, &req, &state).unwrap();
    mock.join().unwrap();
    let parsed: Value = serde_json::from_str(res["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(parsed["completed"], 1);
    let w = &parsed["workers"][0];
    assert_eq!(w["mode"], "worktree");
    assert_eq!(w["changedFiles"], json!(["src/extra.rs", "src/lib.rs"]));
    let patch = w["patch"].as_str().unwrap();
    assert!(patch.contains("+    a + b") && patch.contains("+pub const OK: bool = true;"));
    // Parent repo stays 100% clean & RAII guard removed the sandbox!
    assert_eq!(
        std::fs::read_to_string(repo.join("src/lib.rs")).unwrap(),
        orig
    );
    assert!(!repo.join("src/extra.rs").exists());
    assert!(
        tiny_git::AgentSandbox::list(&home, &repo)
            .unwrap()
            .is_empty()
    );

    // A read-only (delegated worker) policy blocks `mode: "worktree"` before creating any sandbox!
    *perms.lock().unwrap() = SessionPermissions::read_only();
    assert!(execute(&mut scope, &mut conn, "swarm-1", &wt_args, &req, &state).is_err());
}
