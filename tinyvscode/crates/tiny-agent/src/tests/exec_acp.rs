//! Tests for [`ExecGovernor`] and `ACP` `terminal/*` protocol handlers.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use crate::acp::{AcpClient, AcpEvent, FsAccess, SpawnOptions};
use crate::exec::{ExecGovernor, ExecSpec};

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-agent-tests")
            .join(format!("exec-{}-{tag}-{n}", std::process::id()));
        std::fs::create_dir_all(&base).expect("create .octocode/tmp/tiny-agent-tests dir");
        Self(base)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct NoopFs;

impl FsAccess for NoopFs {
    fn read_text_file(
        &mut self,
        _relative_path: &str,
        _line: Option<usize>,
        _limit: Option<usize>,
    ) -> anyhow::Result<String> {
        Ok(String::new())
    }

    fn write_text_file(&mut self, _relative_path: &str, _content: &str) -> anyhow::Result<()> {
        Ok(())
    }
}

#[test]
fn exec_governor_enforces_eof_ci_env_truncation_idle_kill_and_build_slots() {
    let scratch = ScratchDir::new("gov");
    let gov = ExecGovernor::new(1, Duration::from_millis(250));

    // 1. Stdin is /dev/null (immediate EOF) + CI env injected.
    let tid = gov
        .create(ExecSpec {
            command: "if read -r _line; then echo bad; else printf 'eof:%s:%s' \"$CI\" \"$GIT_TERMINAL_PROMPT\"; fi".into(),
            args: None,
            cwd: scratch.0.clone(),
            env: vec![],
            output_byte_limit: None,
            wall_timeout: None,
        })
        .expect("create eof session");
    let exit = gov
        .wait_for_exit(&tid, Duration::from_secs(5))
        .expect("eof wait");
    assert_eq!(exit.exit_code, Some(0));
    let out = gov.output(&tid).expect("eof output");
    assert_eq!(out.output, "eof:1:0");
    assert!(!out.truncated);
    gov.release(&tid).expect("release eof");

    // 2. Output byte limit caps buffer cleanly on UTF-8 boundary and marks truncated = true.
    let tid_cap = gov
        .create(ExecSpec {
            command: "python3 -c 'print(\"é\" * 400, end=\"\")'".into(),
            args: None,
            cwd: scratch.0.clone(),
            env: vec![],
            output_byte_limit: Some(256),
            wall_timeout: None,
        })
        .expect("create capped session");
    gov.wait_for_exit(&tid_cap, Duration::from_secs(5))
        .expect("capped wait");
    let capped = gov.output(&tid_cap).expect("capped output");
    assert!(capped.truncated);
    assert!(capped.output.len() <= 256);
    assert!(!capped.output.contains('\u{fffd}'));
    gov.release(&tid_cap).expect("release capped");
}

#[test]
fn exec_governor_enforces_idle_group_kill_and_build_slot_semaphore() {
    let scratch = ScratchDir::new("gov-kill");
    let gov = ExecGovernor::new(1, Duration::from_millis(250));

    // 1. Idle-output stall kills entire process group including spawned grandchild.
    let pid_file = scratch.0.join("grandchild.pid");
    let stall_tid = gov
        .create(ExecSpec {
            command: format!(
                "sh -c 'sleep 60 & echo $! > \"{}\"; wait'",
                pid_file.display()
            ),
            args: None,
            cwd: scratch.0.clone(),
            env: vec![],
            output_byte_limit: None,
            wall_timeout: None,
        })
        .expect("create stalled session");
    let stall_exit = gov
        .wait_for_exit(&stall_tid, Duration::from_secs(5))
        .expect("stall killed by idle watchdog");
    assert_eq!(stall_exit.exit_code, None);
    assert!(
        stall_exit
            .signal
            .as_deref()
            .is_some_and(|s| s.contains("idle timeout")),
        "unexpected signal: {stall_exit:?}"
    );
    let gpid: u32 = std::fs::read_to_string(&pid_file)
        .expect("grandchild pid recorded")
        .trim()
        .parse()
        .expect("numeric pid");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut dead = false;
    while Instant::now() < deadline {
        let alive = std::process::Command::new("/bin/kill")
            .args(["-0", &gpid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !alive {
            dead = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(dead, "idle timeout must kill grandchild pid {gpid}");
    gov.release(&stall_tid).expect("release stall");

    // 4. Counting build semaphore serializes heavy commands when max_concurrent_builds = 1.
    let gov_slots = ExecGovernor::new(1, Duration::from_secs(10));
    let log_file = scratch.0.join("slots.log");
    let cmd_a = format!(
        "# cargo check\nprintf 'A1\\n' >> \"{0}\"; sleep 0.12; printf 'A2\\n' >> \"{0}\"",
        log_file.display()
    );
    let cmd_b = format!(
        "# cargo test\nprintf 'B1\\n' >> \"{0}\"; printf 'B2\\n' >> \"{0}\"",
        log_file.display()
    );
    let ta = gov_slots
        .create(ExecSpec {
            command: cmd_a,
            args: None,
            cwd: scratch.0.clone(),
            env: vec![],
            output_byte_limit: None,
            wall_timeout: None,
        })
        .expect("slot a");
    std::thread::sleep(Duration::from_millis(25));
    let tb = gov_slots
        .create(ExecSpec {
            command: cmd_b,
            args: None,
            cwd: scratch.0.clone(),
            env: vec![],
            output_byte_limit: None,
            wall_timeout: None,
        })
        .expect("slot b");
    gov_slots
        .wait_for_exit(&ta, Duration::from_secs(5))
        .expect("wait a");
    gov_slots
        .wait_for_exit(&tb, Duration::from_secs(5))
        .expect("wait b");
    let order: Vec<String> = std::fs::read_to_string(&log_file)
        .expect("read slots log")
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(order, vec!["A1", "A2", "B1", "B2"]);
}

const FAKE_TERMINAL_ACP_PY: &str = r#"import json, sys

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

def recv():
    line = sys.stdin.readline()
    return json.loads(line) if line else None

init = recv()
has_term = init["params"]["clientCapabilities"].get("terminal") is True
send({
    "jsonrpc": "2.0",
    "id": init["id"],
    "result": {"protocolVersion": 1, "agentInfo": {"name": f"term-{str(has_term).lower()}"}},
})

while True:
    msg = recv()
    if msg is None:
        break
    if msg.get("method") == "session/new":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"sessionId": "s1"}})
    elif msg.get("method") == "session/prompt":
        prompt_id = msg["id"]
        # Reject escaping cwd
        send({"jsonrpc": "2.0", "id": 200, "method": "terminal/create", "params": {"command": "pwd", "cwd": "../.."}})
        bad = recv()
        escape_rejected = "error" in bad

        # Create real terminal, wait, read output, release
        send({
            "jsonrpc": "2.0",
            "id": 201,
            "method": "terminal/create",
            "params": {"command": "printf 'hi-%s' \"$FOO\"", "env": [{"name": "FOO", "value": "bar"}]},
        })
        created = recv()
        if "error" in created:
            send({"jsonrpc": "2.0", "method": "session/update", "params": {
                "sessionId": "s1",
                "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "DENIED"}}
            }})
        else:
            tid = created["result"]["terminalId"]
            send({"jsonrpc": "2.0", "id": 202, "method": "terminal/wait_for_exit", "params": {"terminalId": tid}})
            waited = recv()
            send({"jsonrpc": "2.0", "id": 203, "method": "terminal/output", "params": {"terminalId": tid}})
            out = recv()
            send({"jsonrpc": "2.0", "id": 204, "method": "terminal/release", "params": {"terminalId": tid}})
            _ = recv()
            summary = f"{escape_rejected}:{waited['result']['exitCode']}:{out['result']['output']}"
            send({"jsonrpc": "2.0", "method": "session/update", "params": {
                "sessionId": "s1",
                "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": summary}}
            }})
        send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "end_turn"}})
"#;

#[test]
fn acp_terminal_methods_serve_trusted_and_refuse_restricted() {
    let scratch = ScratchDir::new("acp-term");
    let script = scratch.0.join("fake_term_agent.py");
    std::fs::write(&script, FAKE_TERMINAL_ACP_PY).expect("write script");

    // 1. Trusted workspace (`allow_terminal = true`)
    let (tx, rx) = mpsc::channel();
    let chunks = Arc::new(Mutex::new(String::new()));
    let chunks_cb = Arc::clone(&chunks);
    let client = AcpClient::spawn(
        SpawnOptions::new(
            format!("python3 \"{}\"", script.display()),
            scratch.0.clone(),
            true,
        ),
        Box::new(NoopFs),
        move |ev| {
            if let AcpEvent::AgentChunk { text, .. } = &ev
                && let Ok(mut g) = chunks_cb.lock()
            {
                g.push_str(text);
            }
            let _ = tx.send(ev);
        },
    )
    .expect("spawn trusted acp");

    let init = rx.recv_timeout(Duration::from_secs(5)).expect("init");
    assert!(matches!(init, AcpEvent::Initialized(caps) if caps.agent_name == "term-true"));
    client.new_session().expect("new_session");
    let _ = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("session ready");
    client.prompt("s1", "run").expect("prompt");
    loop {
        let ev = rx.recv_timeout(Duration::from_secs(5)).expect("turn event");
        if matches!(ev, AcpEvent::TurnFinished { .. }) {
            break;
        }
    }
    assert_eq!(chunks.lock().expect("lock").as_str(), "True:0:hi-bar");
    drop(client);

    // 2. Restricted workspace (`allow_terminal = false`) omits capability and refuses `terminal/create`.
    let (rtx, rrx) = mpsc::channel();
    let rchunks = Arc::new(Mutex::new(String::new()));
    let rchunks_cb = Arc::clone(&rchunks);
    let rclient = AcpClient::spawn(
        SpawnOptions::new(
            format!("python3 \"{}\"", script.display()),
            scratch.0.clone(),
            false,
        ),
        Box::new(NoopFs),
        move |ev| {
            if let AcpEvent::AgentChunk { text, .. } = &ev
                && let Ok(mut g) = rchunks_cb.lock()
            {
                g.push_str(text);
            }
            let _ = rtx.send(ev);
        },
    )
    .expect("spawn restricted acp");
    let rinit = rrx.recv_timeout(Duration::from_secs(5)).expect("rinit");
    assert!(matches!(rinit, AcpEvent::Initialized(caps) if caps.agent_name == "term-false"));
    rclient.new_session().expect("rnew_session");
    let _ = rrx.recv_timeout(Duration::from_secs(5)).expect("rsession");
    rclient.prompt("s1", "run").expect("rprompt");
    loop {
        let ev = rrx.recv_timeout(Duration::from_secs(5)).expect("rturn");
        if matches!(ev, AcpEvent::TurnFinished { .. }) {
            break;
        }
    }
    assert_eq!(rchunks.lock().expect("lock").as_str(), "DENIED");
}

#[test]
fn every_command_gets_the_base_env_and_its_own_env_overrides_it() {
    let scratch = ScratchDir::new("gov-env");
    let base = vec![
        ("PORT_BASE".to_owned(), "41000".to_owned()),
        ("TMPDIR".to_owned(), "/sandbox/tmp".to_owned()),
    ];
    let gov = ExecGovernor::with_env(
        crate::exec::BuildSemaphore::new(1),
        Duration::from_secs(5),
        base,
    );
    let tid = gov
        .create(ExecSpec {
            command: "printf '%s:%s' \"$PORT_BASE\" \"$TMPDIR\"".into(),
            args: None,
            cwd: scratch.0.clone(),
            env: vec![("TMPDIR".to_owned(), "/own/tmp".to_owned())],
            output_byte_limit: None,
            wall_timeout: None,
        })
        .expect("create env session");
    gov.wait_for_exit(&tid, Duration::from_secs(5))
        .expect("env wait");
    assert_eq!(
        gov.output(&tid).expect("env output").output,
        "41000:/own/tmp"
    );
    gov.release(&tid).expect("release env");
}
