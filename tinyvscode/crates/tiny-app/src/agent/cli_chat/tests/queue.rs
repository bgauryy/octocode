use super::*;

/// Waiting messages up to a slash command go as one joined prompt; the command goes alone;
/// nothing goes while the turn runs or after it stopped or failed, until Resume.
#[test]
fn the_queue_batches_like_the_tiny_agent_and_holds_after_a_stop_or_failure() {
    let mut session = running(Provider::Claude);
    session.run = None;
    for text in ["two", "three", "/compact", "four"] {
        session.enqueue(text.into()).unwrap();
    }
    assert_eq!(session.next_batch().as_deref(), Some("two\n\nthree"));
    assert_eq!(session.next_batch().as_deref(), Some("/compact"));
    session.turns.last_mut().unwrap().outcome = Outcome::Stopped;
    session.finish();
    assert!(session.queue_held, "a stopped turn holds what waits");
    assert_eq!(session.next_batch(), None);
    session.queue_held = false;
    assert_eq!(session.next_batch().as_deref(), Some("four"));
    session.finish();
    assert!(!session.queue_held, "an empty queue is never held");
    for n in 0..crate::agent::acp::queue::MAX_QUEUED {
        session.enqueue(n.to_string()).unwrap();
    }
    assert!(session.enqueue("over".into()).is_err());
}

/// The real path: messages sent while the CLI runs wait, then go as one joined turn once
/// the first ends, without another click.
#[cfg(unix)]
#[test]
fn messages_sent_while_the_cli_runs_are_sent_when_its_turn_ends() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let cli = home.path().join("fake-claude");
    std::fs::write(
        &cli,
        "#!/bin/sh\nsleep 0.4\n\
         echo '{\"type\":\"assistant\",\"session_id\":\"s1\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"OK\"}]}}'\n",
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let state = &mut app.agent.cli_chat;
    state.open = true;
    state.available = vec![(Provider::Claude, Some(cli)), (Provider::Codex, None)];
    state.active_mut().draft = "one".into();
    let ctx = tiny_ui::typeface::test_context();
    click(&ctx, &mut app, 400.0, "CLI Send");
    assert!(app.agent.cli_chat.active().running());
    for text in ["two", "three"] {
        app.agent.cli_chat.active_mut().draft = text.into();
        app.send_cli_chat();
    }
    let session = app.agent.cli_chat.active();
    assert_eq!(session.queue, ["two", "three"]);
    assert!(
        session.draft.is_empty(),
        "a queued message leaves the draft"
    );
    frame(&ctx, &mut app, 400.0, vec![]);
    assert!(
        button_rect(&ctx, "CLI queued remove 1").is_some(),
        "queue shown"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        app.agent.cli_chat.poll(&ctx);
        app.pump_cli_queues();
        let session = app.agent.cli_chat.active();
        if session.turns.len() == 2 && !session.running() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let session = app.agent.cli_chat.active();
    let prompts: Vec<_> = session.turns.iter().map(|t| t.prompt.as_str()).collect();
    assert_eq!(prompts, ["one", "two\n\nthree"]);
    assert!(session.turns.iter().all(|t| t.outcome == Outcome::Done));
    assert!(session.queue.is_empty());
}
