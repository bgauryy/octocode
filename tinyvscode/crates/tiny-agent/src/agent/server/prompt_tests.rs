use super::*;
use crate::direct::history::History;
#[test]
fn advisor_receives_only_current_explicit_task_and_attachment_stays_first_across_followups() {
    let first = advisor_input("/delegate Review\n\nAttached editor context: a.rs\nrecord")
        .unwrap()
        .unwrap();
    let second = advisor_input("/delegate Reconsider\n\nAttached editor context: a.rs\nrecord")
        .unwrap()
        .unwrap();
    assert!(
        matches!((&first[..], &second[..]), ([Message::User(a), Message::User(t)], [Message::User(b), Message::User(u)]) if a == b && a.contains("record") && t == "Review" && u == "Reconsider")
    );
    assert!(advisor_input("/delegate").is_err());
    assert!(advisor_input("/delegate-skill args").unwrap().is_none());
}

#[test]
fn interrupted_task_survives_restart_and_enters_explicit_continuation_once() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let journal = History(dir.path().to_owned(), None);
    let mut session = super::super::Session {
        model: "model".into(),
        cwd: "workspace".into(),
        history: vec![],
        pending: None,
        last_request: None,
        external: vec![],
        permissions: std::sync::Arc::default(),
        cache_policy: crate::direct::CachePolicy::Short,
    };
    let key = "direct-recover";
    journal
        .write(key, &session.cwd, &[], false, &session.model)
        .unwrap();
    let (locked, first) = session
        .begin(&journal, key, "model", "Original task".into(), 0)
        .unwrap();
    assert_eq!(first.len(), 1);
    assert!(journal.lock(key).is_err());
    drop(locked);
    let (stored, pending, _) = journal.load(key, &session.cwd).unwrap();
    assert!(pending);
    assert!(matches!(stored.as_slice(),[Message::User(s)] if s=="Original task"));
    session.history = stored;
    let (_lock, next) = session
        .begin(&journal, key, "model", "Continue".into(), 0)
        .unwrap();
    assert!(
        matches!(next.as_slice(),[Message::User(first),Message::Assistant(warning),Message::User(last)] if first=="Original task" && warning==compact::INTERRUPTED && last=="Continue")
    );
}

#[test]
fn subagent_slash_keeps_journal_clean_for_subsequent_agent_turns() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let journal = History(dir.path().to_owned(), None);
    let mut session = super::super::Session {
        model: "model".into(),
        cwd: "workspace".into(),
        history: vec![],
        pending: None,
        last_request: None,
        external: vec![],
        permissions: std::sync::Arc::default(),
        cache_policy: crate::direct::CachePolicy::Short,
    };
    let key = "direct-subagent";
    journal
        .write(key, &session.cwd, &[], false, &session.model)
        .unwrap();
    let raw = "/subagent Audit lock ordering";
    let wrapped = crate::direct::warm_follow::parse_subagent_slash(raw)
        .unwrap()
        .unwrap();
    let extra = wrapped.len().saturating_sub(raw.len());
    let (_lock, mut messages) = session
        .begin(&journal, key, "model", raw.into(), extra)
        .unwrap();
    apply_ephemeral_subagent(&mut messages, &session.history, wrapped);
    assert!(
        messages
            .last()
            .unwrap()
            .parts()
            .1
            .contains("do NOT call any tools")
    );
    assert_eq!(session.history.last().unwrap().parts().1, raw);
    let (reloaded, _, _) = journal.load(key, &session.cwd).unwrap();
    assert!(
        !reloaded
            .last()
            .unwrap()
            .parts()
            .1
            .contains("do NOT call any tools")
    );
}

#[test]
fn a_prompt_that_would_overflow_checkpoints_earlier_turns_and_still_runs() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let journal = History(dir.path().to_owned(), None);
    let earlier = "old evidence ".repeat(MAX_CONTEXT_BYTES / 13);
    let mut session = super::super::Session {
        model: "model".into(),
        cwd: "workspace".into(),
        history: vec![
            Message::User(earlier),
            Message::Assistant("Old answer".into()),
        ],
        pending: None,
        last_request: None,
        external: vec![],
        permissions: std::sync::Arc::default(),
        cache_policy: crate::direct::CachePolicy::Short,
    };
    let key = "direct-overflow";
    journal
        .write(key, &session.cwd, &session.history, false, &session.model)
        .unwrap();
    let next = Message::User("next step ".repeat(1_000));
    let (_lock, messages, compacted) = session
        .begin_msg(
            &journal,
            (key, "model"),
            (crate::direct::Wire::OpenAiChat, None),
            next,
            0,
        )
        .unwrap();
    let (before, after) = compacted.expect("an automatic checkpoint");
    assert!(after < before);
    let sent: usize = messages.iter().map(Message::context_bytes).sum();
    assert!(sent <= MAX_CONTEXT_BYTES);
    assert!(messages.last().unwrap().parts().1.starts_with("next step"));
    let (rows, pending, _) = journal.load(key, "workspace").unwrap();
    assert!(pending);
    assert!(rows.iter().any(|m| matches!(m, Message::Checkpoint { .. })));
    // The original evidence stays in the journal; only the model context is summarized.
    assert!(rows[0].parts().1.starts_with("old evidence"));
}

#[test]
fn a_prompt_too_large_on_its_own_is_refused_without_journaling() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-direct-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let journal = History(dir.path().to_owned(), None);
    let mut session = super::super::Session {
        model: "model".into(),
        cwd: "workspace".into(),
        history: vec![],
        pending: None,
        last_request: None,
        external: vec![],
        permissions: std::sync::Arc::default(),
        cache_policy: crate::direct::CachePolicy::Short,
    };
    let key = "direct-huge";
    journal
        .write(key, &session.cwd, &[], false, &session.model)
        .unwrap();
    let huge = "x".repeat(MAX_CONTEXT_BYTES + 1);
    let err = session.begin(&journal, key, "model", huge, 0).unwrap_err();
    assert!(err.to_string().contains("does not fit"));
    assert!(session.history.is_empty());
}
