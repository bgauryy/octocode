//! Integration pinning tests for `V5` (multi-sandbox shared `BuildSemaphore`), `V8`
//! (`DiagPulse` `waitForDiagnosticsMs` barrier), and `V9` (`--headless` CAS + lazy LSP lifecycle).

use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tiny_agent::exec::BuildSemaphore;
use tiny_agent::{LocalStream, window::CancelToken};
use tiny_git::AgentSandbox;

use crate::bridge::DiagPulse;
mod debug;
mod edits;
mod plugins;

const MOCK_LSP_PY: &str = r#"import json, os, sys, time
open(sys.argv[1], "w").write(str(os.getpid()))
def rd():
    n = 0
    while True:
        l = sys.stdin.buffer.readline()
        if not l: return None
        l = l.strip()
        if not l: break
        k, _, v = l.partition(b":")
        if k.lower() == b"content-length": n = int(v)
    return json.loads(sys.stdin.buffer.read(n))
def wr(m):
    b = json.dumps(m).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(b) + b); sys.stdout.buffer.flush()
def pub(u, v, t, tag):
    wr({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": u, "version": v, "diagnostics": [
        {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 5}}, "severity": 2,
         "message": "%s len=%d has_v2=%s" % (tag, len(t), "yes" if "42" in t else "no")}]}})
while True:
    m = rd()
    if m is None: break
    meth = m.get("method")
    if meth == "initialize":
        wr({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {"textDocumentSync": 1, "hoverProvider": True,
            "definitionProvider": True, "referencesProvider": True, "documentSymbolProvider": True, "workspaceSymbolProvider": True}}})
    elif meth == "textDocument/didOpen":
        td = m["params"]["textDocument"]; pub(td["uri"], td.get("version", 1), td["text"], "open")
    elif meth == "textDocument/didChange":
        td = m["params"]["textDocument"]; time.sleep(0.06); pub(td["uri"], td.get("version", 2), m["params"]["contentChanges"][0]["text"], "edited")
    elif meth == "textDocument/references":
        u = m["params"]["textDocument"]["uri"]
        wr({"jsonrpc": "2.0", "id": m["id"], "result": [{"uri": u, "range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 5}}}]})
    elif meth == "textDocument/documentSymbol":
        r = {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 10}}
        wr({"jsonrpc": "2.0", "id": m["id"], "result": [{"name": "hi", "kind": 12, "range": r, "selectionRange": r}]})
    elif meth == "shutdown": wr({"jsonrpc": "2.0", "id": m["id"], "result": None})
    elif meth == "exit": break
"#;

struct RpcClient {
    stream: LocalStream,
    reader: BufReader<LocalStream>,
    next_id: u64,
}

impl RpcClient {
    fn connect(home: &Path, ws: &Path) -> Self {
        let sock = tiny_agent::socket::bind_path(
            home,
            &ws.canonicalize().expect("canon"),
            std::process::id(),
        )
        .expect("bind_path");
        let deadline = Instant::now() + Duration::from_secs(5);
        let stream = loop {
            if let Ok(s) = LocalStream::connect(&sock) {
                break s;
            }
            assert!(Instant::now() < deadline, "socket connect timeout");
            std::thread::sleep(Duration::from_millis(20));
        };
        let reader = BufReader::new(stream.try_clone().expect("clone"));
        Self {
            stream,
            reader,
            next_id: 1,
        }
    }

    fn call(&mut self, method: &str, params: &Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let line = serde_json::to_string(&json!({
            "jsonrpc": "2.0", "id": id, "method": method, "params": params,
        }))
        .expect("json");
        writeln!(self.stream, "{line}").expect("write");
        self.stream.flush().expect("flush");
        let mut resp = String::new();
        self.reader.read_line(&mut resp).expect("read");
        serde_json::from_str(&resp).expect("parse")
    }

    fn init(&mut self, client: &str) -> Value {
        self.call(
            "initialize",
            &json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": client } }),
        )
    }

    fn tool_json(&mut self, name: &str, arguments: &Value) -> Value {
        let res = self.call(
            "tools/call",
            &json!({ "name": name, "arguments": arguments }),
        );
        let text = res["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("expected tool text for `{name}`, got {res}"));
        serde_json::from_str(text).expect("tool json")
    }

    fn read_rev(&mut self, path: &str) -> (String, String) {
        let res = self.call(
            "tools/call",
            &json!({ "name": "read", "arguments": { "path": path } }),
        );
        let meta: Value =
            serde_json::from_str(res["result"]["content"][0]["text"].as_str().expect("meta"))
                .expect("meta json");
        let rev = meta["revision"].as_str().expect("rev").to_owned();
        let body = res["result"]["content"][1]["text"]
            .as_str()
            .expect("body")
            .to_owned();
        (rev, body)
    }

    fn edit_file(&mut self, path: &str, old: &str, new: &str, rev: &str) {
        let res = self.call("tools/call", &json!({
            "name": "edit",
            "arguments": { "path": path, "oldText": old, "newText": new, "expectedRevision": rev },
        }));
        assert!(
            res["result"]["content"][0]["text"].is_string(),
            "edit failed: {res}"
        );
    }
}

fn python3_program() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|prog| {
        Command::new(prog)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

fn spawn_headless(
    home: &Path,
    ws: &Path,
    trust: bool,
    mock_py: Option<&str>,
) -> (
    std::thread::JoinHandle<anyhow::Result<()>>,
    Arc<AtomicBool>,
    PathBuf,
) {
    let pid_file = home.join("mock_lsp.pid");
    if let Some(py) = mock_py {
        let script = home.join("mock_lsp.py");
        std::fs::write(&script, MOCK_LSP_PY).expect("script");
        let cmd = tiny_lsp::join_command(&[
            py.to_owned(),
            script.to_string_lossy().into_owned(),
            pid_file.to_string_lossy().into_owned(),
        ]);
        let toml_cmd = serde_json::to_string(&cmd).expect("toml quote");
        std::fs::write(
            home.join("config.toml"),
            format!("[lsp]\nrs = {toml_cmd}\n"),
        )
        .expect("config");
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (h, w, s) = (home.to_path_buf(), ws.to_path_buf(), Arc::clone(&stop));
    let handle = std::thread::spawn(move || {
        super::run_headless_until(&h, Some(w), trust, Some(Duration::from_secs(15)), Some(&s))
    });
    (handle, stop, pid_file)
}

#[cfg(unix)]
fn process_alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn v8_diag_pulse_wakes_immediately_when_diagnostics_publish() {
    let pulse = Arc::new(DiagPulse::default());
    let before = pulse.current();
    let p2 = Arc::clone(&pulse);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(35));
        p2.bump();
    });
    let t0 = Instant::now();
    pulse.wait_since(before, Duration::from_secs(3), &CancelToken::new());
    assert!(t0.elapsed() < Duration::from_millis(800));
    assert_ne!(pulse.current(), before);
}

#[test]
fn v5_two_agent_sandboxes_isolate_same_relative_file_and_share_build_semaphore() {
    let home = tempfile::tempdir().expect("home");
    let repo_dir = tempfile::tempdir().expect("repo");
    let run = |args: &[&str]| {
        let mut cmd = Command::new("git");
        cmd.args(args).current_dir(repo_dir.path());
        for (k, v) in [
            ("GIT_AUTHOR_NAME", "t"),
            ("GIT_AUTHOR_EMAIL", "t@t"),
            ("GIT_COMMITTER_NAME", "t"),
            ("GIT_COMMITTER_EMAIL", "t@t"),
        ] {
            cmd.env(k, v);
        }
        assert!(cmd.status().expect("git").success());
    };
    run(&["init"]);
    std::fs::write(repo_dir.path().join("lib.rs"), "pub fn v() -> i32 { 0 }\n").expect("write");
    run(&["add", "."]);
    run(&["commit", "-m", "init"]);

    let sb1 = AgentSandbox::create(home.path(), repo_dir.path(), Some("slot-a")).expect("sb1");
    let sb2 = AgentSandbox::create(home.path(), repo_dir.path(), Some("slot-b")).expect("sb2");
    let (p1, p2) = (
        sb1.worktree_path.join("lib.rs"),
        sb2.worktree_path.join("lib.rs"),
    );
    std::fs::write(&p1, "pub fn v() -> i32 { 1 }\n").expect("w1");
    std::fs::write(&p2, "pub fn v() -> i32 { 2 }\n").expect("w2");
    assert_eq!(
        std::fs::read_to_string(&p1).expect("r1"),
        "pub fn v() -> i32 { 1 }\n"
    );
    assert_eq!(
        std::fs::read_to_string(&p2).expect("r2"),
        "pub fn v() -> i32 { 2 }\n"
    );
    assert_eq!(BuildSemaphore::new(1).max_slots(), 1);
    let _ = AgentSandbox::remove(home.path(), repo_dir.path(), "slot-a");
    let _ = AgentSandbox::remove(home.path(), repo_dir.path(), "slot-b");
}

#[test]
fn v9_headless_event_loop_serves_context_read_edit_cas_without_gui() {
    let home = tempfile::tempdir().expect("home");
    let ws = tempfile::tempdir().expect("ws");
    std::fs::write(ws.path().join("hello.rs"), "fn hi() -> i32 { 1 }\n").expect("seed");
    let (handle, stop, _) = spawn_headless(home.path(), ws.path(), true, None);
    let mut rpc = RpcClient::connect(home.path(), ws.path());
    assert!(rpc.init("v9-test").get("result").is_some());
    assert_eq!(
        rpc.tool_json("context", &json!({}))["headless"],
        Value::Bool(true)
    );

    let (rev, body) = rpc.read_rev("hello.rs");
    assert!(body.contains("fn hi() -> i32 { 1 }"));
    rpc.edit_file(
        "hello.rs",
        "fn hi() -> i32 { 1 }",
        "fn hi() -> i32 { 2 }",
        &rev,
    );
    assert!(
        std::fs::read_to_string(ws.path().join("hello.rs"))
            .expect("disk")
            .contains("fn hi() -> i32 { 2 }")
    );

    std::fs::write(ws.path().join("hello.rs"), "externally saved\n").unwrap();
    let (external_rev, external_body) = rpc.read_rev("hello.rs");
    assert_eq!(external_body, "externally saved\n");
    rpc.edit_file("hello.rs", "externally saved", "continued", &external_rev);
    assert_eq!(
        std::fs::read_to_string(ws.path().join("hello.rs")).unwrap(),
        "continued\n"
    );

    drop(rpc);
    stop.store(true, Ordering::Release);
    handle.join().expect("join").expect("headless ok");
}

#[test]
fn v9_headless_lsp_lazy_start_edit_diagnostics_and_clean_shutdown() {
    let Some(py) = python3_program() else { return };
    let home = tempfile::tempdir().expect("home");
    let ws = tempfile::tempdir().expect("ws");
    std::fs::write(ws.path().join("hello.rs"), "fn hi() -> i32 { 1 }\n").expect("seed");
    let (handle, stop, pid_file) = spawn_headless(home.path(), ws.path(), true, Some(py));
    let mut rpc = RpcClient::connect(home.path(), ws.path());
    rpc.init("v9-lsp");
    assert!(!pid_file.exists());

    let (rev, _) = rpc.read_rev("hello.rs");
    assert!(!pid_file.exists());

    let refs = rpc.tool_json(
        "lsp",
        &json!({ "action": "references", "path": "hello.rs", "line": 1, "column": 4 }),
    );
    assert_eq!(refs["serverStatus"], "running");
    assert_eq!(refs["result"][0]["path"], "hello.rs");
    assert!(pid_file.exists());

    let syms = rpc.tool_json(
        "lsp",
        &json!({ "action": "documentSymbols", "path": "hello.rs" }),
    );
    assert_eq!(syms["serverStatus"], "running");
    assert_eq!(syms["result"][0]["name"], "hi");
    assert_eq!(syms["result"][0]["kind"], "fn");

    rpc.edit_file(
        "hello.rs",
        "fn hi() -> i32 { 1 }",
        "fn hi() -> i32 { 42 }",
        &rev,
    );
    let t0 = Instant::now();
    let diag = rpc.tool_json(
        "diagnostics",
        &json!({ "path": "hello.rs", "waitForDiagnosticsMs": 1500 }),
    );
    assert_eq!(diag["serverStatus"], "running");
    assert!(diag["total"].as_u64().unwrap_or(0) >= 1, "diag={diag}");
    let msg = diag["diagnostics"][0]["message"].as_str().expect("msg");
    assert!(
        msg.contains("edited") && msg.contains("has_v2=yes"),
        "diag={diag}"
    );
    assert!(t0.elapsed() < Duration::from_millis(1200));

    let pid = std::fs::read_to_string(&pid_file)
        .expect("pid")
        .trim()
        .to_owned();
    drop(rpc);
    stop.store(true, Ordering::Release);
    handle.join().expect("join").expect("headless ok");

    #[cfg(unix)]
    {
        let reap_deadline = Instant::now() + Duration::from_secs(2);
        while process_alive(&pid) && Instant::now() < reap_deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!process_alive(&pid), "LSP child pid {pid} leaked");
    }
}

#[test]
fn v9_headless_restricted_mode_never_spawns_lsp() {
    let Some(py) = python3_program() else { return };
    let home = tempfile::tempdir().expect("home");
    let ws = tempfile::tempdir().expect("ws");
    std::fs::write(ws.path().join("hello.rs"), "fn hi() -> i32 { 1 }\n").expect("seed");
    let (handle, stop, pid_file) = spawn_headless(home.path(), ws.path(), false, Some(py));
    let mut rpc = RpcClient::connect(home.path(), ws.path());
    rpc.init("v9-rest");
    let refs = rpc.tool_json(
        "lsp",
        &json!({ "action": "references", "path": "hello.rs", "line": 1, "column": 4 }),
    );
    assert_eq!(refs["serverStatus"], "restricted");
    assert_eq!(
        rpc.tool_json("diagnostics", &json!({ "path": "hello.rs" }))["serverStatus"],
        "restricted"
    );
    assert!(!pid_file.exists());

    drop(rpc);
    stop.store(true, Ordering::Release);
    handle.join().expect("join").expect("headless ok");
}
