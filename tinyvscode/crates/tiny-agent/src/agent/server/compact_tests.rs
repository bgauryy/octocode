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
    let journal = History(dir.path().to_owned());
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
    let journal = History(scratch.path().to_owned());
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

#[test]
fn manual_compact_during_a_turn_is_kept_and_answered_when_the_turn_ends() {
    use crate::direct::{binding::Binding, server::HarnessConfig};
    use std::{collections::BTreeMap, sync::Arc};
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let (journal, binding) =
        Binding::prepare(&History(dir.path().to_owned()), None, || Ok(None)).unwrap();
    let key = "direct-queued";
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
    let mut host = Host {
        harness: Arc::new(HarnessConfig {
            default_model: "test".into(),
            models: vec!["test".into()],
            personal_home: dir.path().to_owned(),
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
    };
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
    assert!(matches!(rows.last(), Some(Message::Checkpoint { .. })));
}
