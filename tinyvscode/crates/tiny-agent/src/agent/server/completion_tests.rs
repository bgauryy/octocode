use super::*;

#[test]
fn a_partial_round_survives_restart_and_finishes_in_place_after_other_events() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let temp = tempfile::tempdir_in(scratch).unwrap();
    let journal = History(temp.path().into(), None);
    let key = "direct-partial";
    let mut session = Session {
        model: "model".into(),
        cwd: "workspace".into(),
        external: vec![],
        permissions: std::sync::Arc::default(),
        cache_policy: crate::direct::CachePolicy::Short,
        last_request: None,
        history: vec![Message::User("Apply changes".into())],
        pending: Some(super::super::Pending {
            id: json!(1),
            turn: crate::direct::Turn(std::sync::Arc::default()),
            cancelled: false,
            streamed: false,
            _write_lock: journal.lock(key).unwrap(),
            display: vec![json!({"id":"first"})],
            partial_round: None,
            queued_compact: Vec::new(),
        }),
    };
    journal
        .write(key, &session.cwd, &session.history, true, &session.model)
        .unwrap();
    session
        .record_round(&journal, key, vec![json!("first"), json!("unknown")], false)
        .unwrap();
    let (recovered, pending, _) = journal.load(key, "workspace").unwrap();
    assert!(pending);
    assert!(
        matches!(&recovered[1], Message::ToolExchange {rows,display} if rows[1]=="unknown" && display.len()==1)
    );
    session.history.push(Message::ToolExchange {
        rows: vec![],
        display: vec![json!({"meta":"plan"})].into(),
    });
    session
        .pending
        .as_mut()
        .unwrap()
        .display
        .push(json!({"id":"second"}));
    session
        .record_round(&journal, key, vec![json!("first"), json!("second")], true)
        .unwrap();
    let (rows, _, _) = journal.load(key, "workspace").unwrap();
    assert_eq!(rows.len(), 3);
    assert!(
        matches!(&rows[1],Message::ToolExchange {rows,display} if rows[1]=="second" && display.as_ref()==[json!({"id":"first"}),json!({"id":"second"})])
    );
    assert!(session.pending.as_ref().unwrap().partial_round.is_none());
}

#[test]
fn failed_commit_preserves_history_and_other_chats_can_finish() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let journal = History(dir.path().to_owned(), None);
    // A directory at the target forces atomic replacement to fail even for root.
    std::fs::create_dir(dir.path().join("direct-failed.json")).unwrap();
    let mut session = Session {
        model: "test".into(),
        cwd: "workspace".into(),
        history: vec![Message::User("earlier".into())],
        pending: None,
        external: vec![],
        permissions: std::sync::Arc::default(),
        cache_policy: crate::direct::CachePolicy::Short,
        last_request: None,
    };
    assert!(
        session
            .save_turn(
                &journal,
                "direct-failed",
                vec![json!({"tool":"read"})],
                vec![],
                "answer".into(),
                None
            )
            .is_err()
    );
    assert_eq!(session.history.len(), 1);
    session
        .save_turn(
            &journal,
            "direct-other",
            vec![],
            vec![],
            "done".into(),
            None,
        )
        .unwrap();
    let (rows, pending, _) = journal.load("direct-other", &session.cwd).unwrap();
    assert!(!pending);
    assert_eq!(rows.len(), 2);
}

fn scratch_journal() -> (tempfile::TempDir, History) {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let journal = History(dir.path().to_owned(), None);
    (dir, journal)
}

fn pending_turn(journal: &History, key: &str) -> super::super::Pending {
    super::super::Pending {
        id: json!(7),
        turn: crate::direct::Turn(std::sync::Arc::default()),
        cancelled: false,
        streamed: false,
        _write_lock: journal.lock(key).unwrap(),
        display: vec![
            json!({"sessionUpdate":"tool_call_update","toolCallId":"a","status":"completed"}),
        ],
        partial_round: None,
        queued_compact: Vec::new(),
    }
}

#[test]
fn a_failed_turn_is_closed_in_the_journal_with_a_visible_reason() {
    let (_dir, journal) = scratch_journal();
    let key = "direct-failed-turn";
    let mut session = Session {
        model: "model".into(),
        cwd: "workspace".into(),
        history: vec![Message::User("check hooks".into())],
        pending: None,
        external: vec![],
        permissions: std::sync::Arc::default(),
        cache_policy: crate::direct::CachePolicy::Short,
        last_request: None,
    };
    journal
        .write(key, &session.cwd, &session.history, true, &session.model)
        .unwrap();
    let pending = pending_turn(&journal, key);
    let error = "Provider returned HTTP 400: prompt is too long".to_owned();
    session
        .end_unfinished(&journal, key, pending, Some(error), None, None)
        .unwrap();
    let (rows, still_pending, _) = journal.load(key, "workspace").unwrap();
    assert!(!still_pending, "a failed turn must not look interrupted");
    assert!(matches!(&rows[1], Message::ToolExchange { display, .. } if display.len() == 1));
    let Some(Message::Assistant(note)) = rows.last() else {
        panic!("expected a visible failure reply, got {rows:?}");
    };
    assert!(note.contains("prompt is too long") && note.contains("Check the workspace"));
}

#[test]
fn a_silent_final_reply_after_tools_keeps_no_empty_reply_row() {
    let (_dir, journal) = scratch_journal();
    let key = "direct-silent";
    let mut session = Session {
        model: "model".into(),
        cwd: "workspace".into(),
        history: vec![Message::User("rename it".into())],
        pending: None,
        external: vec![],
        permissions: std::sync::Arc::default(),
        cache_policy: crate::direct::CachePolicy::Short,
        last_request: None,
    };
    journal
        .write(key, &session.cwd, &session.history, true, &session.model)
        .unwrap();
    let shown = session
        .save_turn(
            &journal,
            key,
            vec![json!({"role":"tool"})],
            vec![],
            String::new(),
            None,
        )
        .unwrap();
    assert!(shown.is_none());
    let (rows, pending, _) = journal.load(key, "workspace").unwrap();
    assert!(!pending);
    assert!(
        !rows
            .iter()
            .any(|m| matches!(m, Message::Assistant(text) if text.is_empty()))
    );
}
