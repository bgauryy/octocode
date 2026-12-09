use super::{Full, MAX_QUEUED, PromptQueue, prepend, runs_alone};

fn queue(items: &[&str]) -> PromptQueue {
    let mut queue = PromptQueue::default();
    for item in items {
        queue.push(item).unwrap();
    }
    queue
}

fn waiting(queue: &PromptQueue) -> Vec<&str> {
    queue.iter().collect()
}

#[test]
fn messages_wait_in_order_and_blank_text_is_ignored() {
    let mut queue = queue(&["first", "  second  "]);
    assert_eq!(queue.push("   "), Ok(2));
    assert_eq!(waiting(&queue), ["first", "second"]);
}

#[test]
fn the_queue_refuses_the_message_after_its_bound() {
    let mut queue = PromptQueue::default();
    for i in 0..MAX_QUEUED {
        assert_eq!(queue.push(&i.to_string()), Ok(i + 1));
    }
    assert_eq!(queue.push("one more"), Err(Full));
    assert_eq!(queue.len(), MAX_QUEUED);
}

#[test]
fn plain_messages_coalesce_into_one_prompt_with_blank_lines() {
    let mut queue = queue(&["fix the test", "and the docs", "then run lint"]);
    assert_eq!(
        queue.next_batch().as_deref(),
        Some("fix the test\n\nand the docs\n\nthen run lint")
    );
    assert!(queue.is_empty() && queue.next_batch().is_none());
}

#[test]
fn slash_commands_run_alone_and_split_the_batches_around_them() {
    let mut queue = queue(&[
        "a",
        "b",
        "/compact keep the plan",
        "/fork",
        "c",
        "/review x",
    ]);
    let mut batches = Vec::new();
    while let Some(batch) = queue.next_batch() {
        batches.push(batch);
    }
    assert_eq!(
        batches,
        [
            "a\n\nb",
            "/compact keep the plan",
            "/fork",
            "c",
            "/review x"
        ]
    );
    assert!(runs_alone(" /compact") && !runs_alone("a /path"));
}

#[test]
fn a_stop_or_an_error_holds_the_queue_until_the_user_resumes() {
    for stop in [
        PromptQueue::stopped as fn(&mut PromptQueue),
        PromptQueue::hold,
    ] {
        let mut queue = queue(&["next"]);
        stop(&mut queue);
        assert!(queue.is_held() && queue.next_batch().is_none());
        assert_eq!(waiting(&queue), ["next"]);
        queue.resume();
        assert_eq!(queue.next_batch().as_deref(), Some("next"));
    }
    let mut empty = PromptQueue::default();
    empty.hold();
    empty.push("typed after the error").unwrap();
    assert!(!empty.is_held(), "an empty queue has nothing to hold");
}

#[test]
fn send_now_moves_a_message_first_and_survives_the_stop_it_asks_for() {
    let mut queue = queue(&["a", "b", "c"]);
    queue.hold();
    queue.send_now(2);
    assert!(!queue.is_held());
    queue.stopped();
    assert!(
        !queue.is_held(),
        "the stop Send now asked for does not hold"
    );
    assert_eq!(queue.next_batch().as_deref(), Some("c\n\na\n\nb"));
    queue.push("later").unwrap();
    queue.stopped();
    assert!(queue.is_held(), "a later stop holds again");
}

#[test]
fn a_sent_batch_clears_a_pending_send_now() {
    let mut queue = queue(&["a", "b"]);
    queue.send_now(1);
    assert_eq!(queue.next_batch().as_deref(), Some("b\n\na"));
    queue.push("c").unwrap();
    queue.stopped();
    assert!(queue.is_held());
}

#[test]
fn edit_and_remove_take_one_message_and_keep_the_draft() {
    let mut queue = queue(&["a", "b", "c"]);
    let mut draft = "typed".to_owned();
    assert!(queue.edit(1, &mut draft));
    assert_eq!(draft, "b\n\ntyped");
    assert_eq!(queue.remove(0).as_deref(), Some("a"));
    assert!(!queue.edit(5, &mut draft));
    queue.hold();
    queue.remove(0);
    assert!(queue.is_empty() && !queue.is_held());
    queue.push("again").unwrap();
    assert_eq!(queue.next_batch().as_deref(), Some("again"));
}

#[test]
fn restoring_returns_every_message_before_the_draft() {
    let mut queue = queue(&["a", "/fork"]);
    queue.hold();
    let mut draft = "typed".to_owned();
    queue.restore_into(&mut draft);
    assert_eq!(draft, "a\n\n/fork\n\ntyped");
    assert!(queue.is_empty() && !queue.is_held());
    let mut blank = String::new();
    prepend(&mut blank, "only");
    assert_eq!(blank, "only");
}

#[test]
fn each_session_keeps_its_own_queue_and_hold() {
    let mut queue = queue(&["for one"]);
    queue.hold();
    queue.park(Some("one"), Some("two"));
    assert!(queue.is_empty());
    queue.push("for two").unwrap();
    queue.park(Some("two"), Some("one"));
    assert_eq!(waiting(&queue), ["for one"]);
    assert!(queue.is_held());
    queue.park(Some("one"), Some("two"));
    assert_eq!(waiting(&queue), ["for two"]);
    queue.remove(0);
    queue.park(Some("two"), None);
    queue.park(None, Some("two"));
    assert!(queue.is_empty(), "an emptied queue is not parked");
}
