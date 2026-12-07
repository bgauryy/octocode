//! Unit and end-to-end tests for `ActivityLog` and the `ACP` v1 client (`AcpClient`).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, bail};

use crate::acp::{AcpClient, AcpEvent, FsAccess, SpawnOptions};
use crate::event::{ActivityLog, AgentEvent, MAX_EVENTS, Outcome};

struct MemoryFs {
    files: Arc<Mutex<BTreeMap<String, String>>>,
}

impl FsAccess for MemoryFs {
    fn read_text_file(
        &mut self,
        relative_path: &str,
        _line: Option<usize>,
        _limit: Option<usize>,
    ) -> Result<String> {
        let guard = self.files.lock().expect("fs lock");
        guard
            .get(relative_path)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("missing `{relative_path}`"))
    }

    fn write_text_file(&mut self, relative_path: &str, content: &str) -> Result<()> {
        let mut guard = self.files.lock().expect("fs lock");
        if relative_path == ".git/config" {
            bail!("refused git config");
        }
        guard.insert(relative_path.to_owned(), content.to_owned());
        Ok(())
    }
}

const FAKE_ACP_PY: &str = r#"import json, sys

cancelled = False

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

for raw in sys.stdin:
    msg = json.loads(raw)
    method = msg.get("method")
    mid = msg.get("id")
    params = msg.get("params") or {}
    if method == "initialize":
        send({
            "jsonrpc": "2.0",
            "id": mid,
            "result": {
                "protocolVersion": 1,
                "agentInfo": {"name": "fake-acp", "version": "1.2.0"},
                "agentCapabilities": {
                    "loadSession": True,
                    "sessionCapabilities": {"list": {}}
                }
            }
        })
    elif method == "session/new":
        mcp = params.get("mcpServers") or []
        assert len(mcp) == 1 and mcp[0]["name"] == "tinyeditor"
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": "sess-1"}})
    elif method == "session/list":
        send({
            "jsonrpc": "2.0",
            "id": mid,
            "result": {
                "sessions": [
                    {"sessionId": "sess-old", "title": "Fix parser", "updatedAt": "12:00"}
                ]
            }
        })
    elif method == "session/load":
        sid = params["sessionId"]
        send({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": sid,
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": "Restored history."}
                }
            }
        })
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method == "session/cancel":
        cancelled = True
    elif method == "session/prompt":
        sid = params["sessionId"]
        text = params["prompt"][0]["text"]
        if text == "cancel-me":
            while True:
                line = sys.stdin.readline()
                if not line:
                    break
                inner = json.loads(line)
                if inner.get("method") == "session/cancel":
                    send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "cancelled"}})
                    break
            continue
        # Unknown update variant must be ignored cleanly.
        send({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {"sessionId": sid, "update": {"sessionUpdate": "unknown_future_event"}}
        })
        send({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": sid,
                "update": {
                    "sessionUpdate": "agent_thought_chunk",
                    "content": {"type": "text", "text": "Checking file..."}
                }
            }
        })
        # Read unsaved editor text through fs/read_text_file.
        send({"jsonrpc": "2.0", "id": 91, "method": "fs/read_text_file", "params": {"path": "src/main.rs"}})
        read_reply = json.loads(sys.stdin.readline())
        current = read_reply["result"]["content"]
        # Ask permission before editing.
        send({
            "jsonrpc": "2.0",
            "id": 92,
            "method": "session/request_permission",
            "params": {
                "sessionId": sid,
                "toolCall": {"toolCallId": "tc-1", "title": "Write src/main.rs"},
                "options": [
                    {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "deny", "name": "Deny", "kind": "reject_once"}
                ]
            }
        })
        perm_reply = json.loads(sys.stdin.readline())
        chosen = perm_reply["result"]["outcome"]["optionId"]
        if chosen == "allow":
            send({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "tool_call",
                        "toolCallId": "tc-1",
                        "title": "Edit src/main.rs",
                        "status": "completed",
                        "locations": [{"path": "src/main.rs", "line": 2}],
                        "content": [{"type": "diff", "path": "src/main.rs"}]
                    }
                }
            })
            send({
                "jsonrpc": "2.0",
                "id": 93,
                "method": "fs/write_text_file",
                "params": {"path": "src/main.rs", "content": current + "// agent\n"}
            })
            _ = json.loads(sys.stdin.readline())
        send({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": sid,
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": "Updated `src/main.rs`."}
                }
            }
        })
        send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn"}})
"#;

fn recv_until<F: Fn(&AcpEvent) -> bool>(rx: &Receiver<AcpEvent>, pred: F) -> Vec<AcpEvent> {
    let mut seen = Vec::new();
    while let Ok(ev) = rx.recv_timeout(Duration::from_secs(5)) {
        let done = pred(&ev);
        seen.push(ev);
        if done {
            return seen;
        }
    }
    panic!("timed out waiting for ACP event; seen: {seen:?}");
}

#[test]
fn activity_log_upserts_in_place_and_bounds_length() {
    let mut log = ActivityLog::default();
    for i in 0..(MAX_EVENTS + 10) {
        log.record(AgentEvent::now(
            format!("id-{i}"),
            "claude",
            "read",
            Outcome::Ok(String::new()),
        ));
    }
    assert_eq!(log.len(), MAX_EVENTS);
    log.upsert(
        AgentEvent::now("tc-live", "acp", "Edit", Outcome::Running).with_target(
            "src/lib.rs",
            Some(7),
            true,
        ),
    );
    log.upsert(AgentEvent::now(
        "tc-live",
        "acp",
        "Edit",
        Outcome::Ok("done".to_owned()),
    ));
    let top = log.iter().next().expect("top event");
    assert_eq!(top.id, "tc-live");
    assert_eq!(top.path.as_deref(), Some("src/lib.rs"));
    assert!(top.has_diff);
    assert_eq!(top.outcome, Outcome::Ok("done".to_owned()));
}

#[test]
fn acp_client_drives_prompt_fs_permission_sessions_and_cancel() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let script = dir.path().join("fake_acp.py");
    std::fs::write(&script, FAKE_ACP_PY).expect("write fake acp");

    let files = Arc::new(Mutex::new(BTreeMap::from([(
        "src/main.rs".to_owned(),
        "fn main() {}\n".to_owned(),
    )])));
    let (tx, rx) = channel();
    let client = AcpClient::spawn(
        SpawnOptions {
            command: format!("python3 \"{}\"", script.display()),
            root: dir.path().to_owned(),
            proxy_exe: Some(PathBuf::from("/usr/local/bin/tinyeditor")),
            socket: Some(dir.path().join("win.sock")),
        },
        Box::new(MemoryFs {
            files: Arc::clone(&files),
        }),
        move |ev| {
            let _ = tx.send(ev);
        },
    )
    .expect("spawn acp");

    let init = recv_until(&rx, |ev| matches!(ev, AcpEvent::Initialized(_)));
    assert!(matches!(
        init.last(),
        Some(AcpEvent::Initialized(caps)) if caps.agent_name == "fake-acp" && caps.can_list_sessions && caps.can_load_session
    ));

    client.new_session().expect("new session");
    recv_until(
        &rx,
        |ev| matches!(ev, AcpEvent::SessionReady { session_id } if session_id == "sess-1"),
    );

    client.prompt("sess-1", "Add comment").expect("prompt");
    let before_perm = recv_until(&rx, |ev| matches!(ev, AcpEvent::PermissionRequest { .. }));
    let Some(AcpEvent::PermissionRequest {
        request_id,
        options,
        ..
    }) = before_perm.last().cloned()
    else {
        panic!("expected permission request");
    };
    assert_eq!(options.len(), 2);
    client
        .answer_permission(request_id, Some("allow"))
        .expect("answer permission");

    let turn = recv_until(&rx, |ev| matches!(ev, AcpEvent::TurnFinished { .. }));
    assert!(turn.iter().any(|ev| matches!(
        ev,
        AcpEvent::ToolCall { update, .. }
            if update.has_diff && update.locations == vec![("src/main.rs".to_owned(), Some(2))]
    )));
    assert!(turn.iter().any(|ev| matches!(
        ev,
        AcpEvent::AgentChunk { text, .. } if text.contains("Updated `src/main.rs`.")
    )));
    assert_eq!(
        files
            .lock()
            .expect("fs")
            .get("src/main.rs")
            .map(String::as_str),
        Some("fn main() {}\n// agent\n")
    );

    // Session list + load + cancel.
    client.list_sessions().expect("list sessions");
    let listed = recv_until(&rx, |ev| matches!(ev, AcpEvent::SessionsListed(_)));
    assert!(matches!(
        listed.last(),
        Some(AcpEvent::SessionsListed(s)) if s.len() == 1 && s[0].id == "sess-old"
    ));

    client.load_session("sess-old").expect("load session");
    let loaded = recv_until(
        &rx,
        |ev| matches!(ev, AcpEvent::SessionReady { session_id } if session_id == "sess-old"),
    );
    assert!(loaded.iter().any(|ev| matches!(
        ev,
        AcpEvent::AgentChunk { text, .. } if text == "Restored history."
    )));

    client.prompt("sess-1", "cancel-me").expect("prompt cancel");
    client.cancel("sess-1").expect("cancel");
    let cancelled = recv_until(&rx, |ev| matches!(ev, AcpEvent::TurnFinished { .. }));
    assert!(matches!(
        cancelled.last(),
        Some(AcpEvent::TurnFinished { stop_reason, .. }) if stop_reason == "cancelled"
    ));
}
