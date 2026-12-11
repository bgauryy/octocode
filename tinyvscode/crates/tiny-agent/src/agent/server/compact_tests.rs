use super::*;
use crate::direct::compact::Prefix;

fn session() -> Session {
    Session {
        model: "test".to_owned(),
        cwd: "/workspace".to_owned(),
        history: vec![
            Message::User("old private transcript original ".repeat(80)),
            Message::Assistant("old reply".into()),
            Message::User("latest task".into()),
            Message::Assistant("latest answer".into()),
        ],
        pending: None,
        last_request: None,
        external: vec![],
        permissions: std::sync::Arc::default(),
        cache_policy: crate::direct::CachePolicy::Short,
    }
}

#[test]
fn checkpoint_shrinks_each_wire_keeps_originals_and_refuses_stale_writers() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let journal = History(dir.path().to_owned(), None);
    for wire in [
        Wire::OpenAiChat,
        Wire::AnthropicMessages {
            adaptive_thinking: true,
        },
        Wire::GeminiGenerateContent,
    ] {
        let mut s = session();
        let key = "direct-checkpoint";
        journal
            .write(key, &s.cwd, &s.history, false, &s.model)
            .unwrap();
        let previous = s.history.len();
        let summary = "historical facts only";
        let receipt = s.checkpoint(&journal, key, wire, summary, false).unwrap();
        assert_eq!(receipt["compacted"], true);
        assert!(receipt["afterBytes"].as_u64() < receipt["beforeBytes"].as_u64());
        assert_eq!(receipt["coveredMessages"], 2);
        assert!(
            journal
                .unchanged(key, &s.cwd, previous, &s.model, &s.model)
                .is_err()
        );
        assert_eq!(
            s.checkpoint(&journal, key, wire, summary, false).unwrap()["compacted"],
            false
        );
        let (rows, pending, _) = journal.load(key, &s.cwd).unwrap();
        assert!(!pending && rows[0].parts().1.contains("original"));
        assert!(
            matches!(rows.last(), Some(Message::Checkpoint {bytes:Some((before,after)), ..})
            if json!(before) == receipt["beforeBytes"] && json!(after) == receipt["afterBytes"])
        );
        let projected = compact::projection(&rows);
        assert_eq!(projected.len(), 3);
        let body = wire.body("test", &projected);
        let encoded = &body[wire.rows_key()];
        assert!(!encoded.to_string().contains("original"));
        let checkpoint = encoded
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row.to_string().contains(summary))
            .unwrap();
        assert_eq!(checkpoint["role"], "user");
        assert!(
            encoded.to_string().contains("latest task")
                && encoded.to_string().contains("latest answer")
        );
    }
}

#[test]
fn failed_checkpoint_and_large_summary_preserve_session_memory() {
    let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&d).unwrap();
    let scratch = tempfile::tempdir_in(d).unwrap();
    let journal = History(scratch.path().to_owned(), None);
    let key = "direct-failed";
    let mut s = session();
    let before = s.history.len();
    let no_gain = s
        .checkpoint(
            &journal,
            key,
            Wire::OpenAiChat,
            &"large".repeat(1800),
            false,
        )
        .unwrap();
    assert_eq!(no_gain["compacted"], false);
    assert_eq!(before, s.history.len());
    // Persisting a file to a directory fails on every supported filesystem.
    std::fs::create_dir(scratch.path().join("direct-failed.json")).unwrap();
    assert!(
        s.checkpoint(&journal, key, Wire::OpenAiChat, "short", false)
            .is_err()
    );
    assert_eq!(before, s.history.len());
    assert!(compact::params(&json!({"summary":"my SECRET"}), Some("SECRET")).is_err());
}

#[test]
fn in_turn_projection_preserves_exact_workspace_and_active_tool_rows() {
    for wire in [
        Wire::OpenAiChat,
        Wire::AnthropicMessages {
            adaptive_thinking: true,
        },
        Wire::GeminiGenerateContent,
    ] {
        let s = session();
        let mut messages = s.history;
        messages.push(Message::User("current user".into()));
        let mut body = wire.body("test", &messages);
        let mut prefix = Prefix::new(wire, &body);
        let offset = usize::from(matches!(wire, Wire::OpenAiChat));
        let guidance = json!({"role":"user","test":"trusted workspace"});
        body[wire.rows_key()]
            .as_array_mut()
            .unwrap()
            .insert(offset, guidance.clone());
        prefix.with_guidance(wire, &body);
        let rows = body[wire.rows_key()].as_array_mut().unwrap();
        let current = rows.last().unwrap().clone();
        let pair = [
            json!({"role":"assistant","test":"function_call"}),
            json!({"role":"tool","test":"function_result"}),
        ];
        rows.extend(pair.clone());
        prefix.apply(wire, &mut body, "notes");
        let compacted = body[wire.rows_key()].as_array().unwrap();
        assert_eq!(compacted[offset], guidance);
        assert_eq!(compacted[offset + 2], current);
        assert_eq!(&compacted[offset + 3..], &pair);
        assert!(!body.to_string().contains("old reply"));
    }
}

/// A host whose session `key` has a running turn, journaled in `dir`.
fn busy_host(dir: &std::path::Path, key: &str) -> Host {
    use crate::direct::{binding::Binding, server::HarnessConfig};
    use std::{collections::BTreeMap, sync::Arc};
    let (journal, binding) = Binding::prepare(&History(dir.to_owned(), None), None, || Ok(None)).unwrap();
    let mut s = session();
    s.history.push(Message::User("current task".into()));
    journal
        .write(key, &s.cwd, &s.history, true, &s.model)
        .unwrap();
    s.pending = Some(super::super::Pending {
        id: json!(1),
        turn: crate::direct::Turn(Arc::default()),
        cancelled: false,
        streamed: false,
        _write_lock: journal.lock(key).unwrap(),
        display: vec![],
        partial_round: None,
        queued_compact: Vec::new(),
    });
    let (tx, _rx) = std::sync::mpsc::sync_channel(1);
    Host {
        harness: Arc::new(HarnessConfig {
            default_model: "test".into(),
            models: vec!["test".into()],
            personal_home: dir.to_owned(),
            ..HarnessConfig::default()
        }),
        wire: Wire::OpenAiChat,
        base_url: "http://127.0.0.1".into(),
        secret: None,
        sessions: BTreeMap::from([(key.to_owned(), s)]),
        events: tx,
        initialized: true,
        journal,
        scanned_cold: false,
        binding,
        approved_mcp: vec![],
        workspace_connector: None,
        terminal_capability: false,
        next_request: 0,
        tool_requests: BTreeMap::new(),
        pinned_hot_mcp: BTreeMap::new(),
        aux_turns: BTreeMap::new(),
    }
}

#[test]
fn manual_compact_during_a_turn_is_kept_and_answered_when_the_turn_ends() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let key = "direct-queued";
    let mut host = busy_host(dir.path(), key);
    // A steer during the turn is queued on the turn and journaled where the model gets it.
    assert_eq!(
        host.steer(key, &json!({"text": "Also check docs"}))
            .unwrap()["queued"],
        true
    );
    let queued = host.sessions[key]
        .pending
        .as_ref()
        .unwrap()
        .turn
        .0
        .lock()
        .unwrap()
        .steer
        .clone();
    assert_eq!(queued, ["Also check docs"]);
    host.tool_update(
        key,
        json!({"sessionUpdate": super::super::steer::STEERED, "text": "Also check docs"}),
    )
    .unwrap();
    assert!(
        matches!(host.sessions[key].history.last(), Some(Message::User(t)) if t == "Also check docs")
    );
    let busy = host
        .rename_session(key, &json!({"title": "Mid-turn"}))
        .unwrap_err();
    assert_eq!(busy.to_string(), "Session has an active turn");
    retry_now_reaches_backoffs(&mut host, key);
    // Without a running swarm call there is no worker to stop.
    let stop = json!({"toolCallId": "swarm-1", "workerId": "w1"});
    let missing = host.stop_worker(key, &stop).unwrap_err().to_string();
    assert!(missing.contains("No running swarm call"), "{missing}");
    let request = json!({"sessionId": key, "summary": "historical facts only"});
    assert!(
        host.compact_or_queue(key, &json!(9), &request)
            .unwrap()
            .is_none()
    );
    assert!(
        host.compact_or_queue(key, &json!(10), &json!({"sessionId": key, "summary": ""}))
            .is_err(),
        "an invalid request is refused at once, not queued"
    );
    host.end_turn(key, Ok(("done".into(), vec![]))).unwrap();
    let session = &host.sessions[key];
    assert!(session.pending.is_none());
    assert!(
        session
            .history
            .iter()
            .any(|m| matches!(m, Message::Checkpoint { .. })),
        "the queued compaction ran after the turn"
    );
    let (rows, pending, _) = host.journal.load(key, "/workspace").unwrap();
    assert!(!pending);
    assert!(
        rows.iter()
            .any(|m| matches!(m, Message::User(t) if t == "Also check docs"))
    );
    let idle = host.steer(key, &json!({"text": "late"})).unwrap_err();
    assert_eq!(idle.to_string(), "no active turn");
    let stop = json!({"toolCallId": "swarm-1", "workerId": "w1"});
    assert_eq!(
        host.stop_worker(key, &stop).unwrap_err().to_string(),
        "no active turn"
    );
    assert!(matches!(rows.last(), Some(Message::Checkpoint { .. })));
    rename_once_idle(&mut host, key);
}

/// A renamed chat lists under its new title; a chat this connection never loaded too.
fn rename_once_idle(host: &mut Host, key: &str) {
    let renamed = host
        .rename_session(key, &json!({"title": "Queued compaction"}))
        .unwrap();
    assert_eq!(renamed["title"], "Queued compaction");
    let cwd = std::env::current_dir()
        .unwrap()
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let other = "direct-unloaded";
    host.journal
        .write(
            other,
            &cwd,
            &[Message::User("first prompt".into())],
            false,
            "test",
        )
        .unwrap();
    host.rename_session(other, &json!({"title": "Named later"}))
        .unwrap();
    let listed = host.journal.list(&cwd).unwrap();
    assert!(
        listed["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["sessionId"] == other && s["title"] == "Named later"),
        "{listed}"
    );
    let (rows, pending, _) = host.journal.load(key, "/workspace").unwrap();
    assert!(!pending);
    assert!(
        rows.iter()
            .any(|m| matches!(m, Message::ToolExchange { display, .. }
        if display.iter().any(|e| e["title"] == "Queued compaction")))
    );
}

/// Retry-now reaches a backoff of the turn or of a running subagent, else does nothing.
fn retry_now_reaches_backoffs(host: &mut Host, key: &str) {
    assert_eq!(host.retry_now(key)["skipped"], false);
    let worker = std::sync::Arc::new(std::sync::Mutex::new(crate::direct::State {
        retry: crate::direct::RetryGate {
            pending: true,
            now: false,
        },
        ..crate::direct::State::default()
    }));
    host.sessions[key]
        .pending
        .as_ref()
        .unwrap()
        .turn
        .0
        .lock()
        .unwrap()
        .swarm_workers = vec![std::sync::Arc::clone(&worker)];
    assert_eq!(host.retry_now(key)["skipped"], true);
    assert!(worker.lock().unwrap().retry.now);
    host.sessions[key]
        .pending
        .as_ref()
        .unwrap()
        .turn
        .0
        .lock()
        .unwrap()
        .swarm_workers
        .clear();
}

#[test]
fn a_thinking_cut_from_the_running_turn_is_journaled() {
    use crate::direct::context::thinking_cut;
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let key = "direct-cut";
    let mut host = busy_host(dir.path(), key);
    let thought = json!({"type":"thinking","thinking":"","signature":"stale"});
    let row = json!({"role":"assistant","content":[thought, {"type":"tool_use","id":"a","name":"read","input":{}}]});
    host.sessions
        .get_mut(key)
        .unwrap()
        .history
        .push(Message::ToolExchange {
            rows: vec![row],
            display: std::sync::Arc::default(),
        });
    let cut = json!({"blocks": [thinking_cut::block_id(&thought)]});
    assert_eq!(host.cut_thinking(key, &cut).unwrap()["cutRows"], 1);
    let (rows, pending, _) = host.journal.load(key, "/workspace").unwrap();
    assert!(pending);
    let Some(Message::ToolExchange { rows, .. }) = rows.last() else {
        panic!("journaled exchange")
    };
    assert_eq!(rows[0]["content"].as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["content"][0]["type"], "tool_use");
}
