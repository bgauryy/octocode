use super::{MAX_ATTACHMENTS, MAX_QUEUED, PromptQueue, Queued, prepend, runs_alone};
use crate::agent::editor_context::Attachment;

/// Adds a text-only message; `Ok` with the new length, or `Err` when the queue is full.
fn add(queue: &mut PromptQueue, text: &str) -> Result<usize, ()> {
    queue.push(Queued::text(text)).map_err(|_| ())
}

fn queue(items: &[&str]) -> PromptQueue {
    let mut queue = PromptQueue::default();
    for item in items {
        add(&mut queue, item).unwrap();
    }
    queue
}

fn waiting(queue: &PromptQueue) -> Vec<&str> {
    queue.iter().map(|(text, _)| text).collect()
}

fn batch(queue: &mut PromptQueue) -> Option<String> {
    queue.next_batch().map(|batch| batch.text)
}

fn carrying(text: &str, labels: &[&str]) -> Queued {
    Queued {
        text: text.into(),
        attachments: labels.iter().map(|label| Attachment::note(label)).collect(),
    }
}

#[test]
fn messages_wait_in_order_and_blank_text_is_ignored() {
    let mut queue = queue(&["first", "  second  "]);
    assert_eq!(add(&mut queue, "   "), Ok(2));
    assert_eq!(waiting(&queue), ["first", "second"]);
}

#[test]
fn the_queue_refuses_the_message_after_its_bound() {
    let mut queue = PromptQueue::default();
    for i in 0..MAX_QUEUED {
        assert_eq!(add(&mut queue, &i.to_string()), Ok(i + 1));
    }
    assert_eq!(add(&mut queue, "one more"), Err(()));
    assert_eq!(queue.len(), MAX_QUEUED);
}

#[test]
fn plain_messages_coalesce_into_one_prompt_with_blank_lines() {
    let mut queue = queue(&["fix the test", "and the docs", "then run lint"]);
    assert_eq!(
        batch(&mut queue).as_deref(),
        Some("fix the test\n\nand the docs\n\nthen run lint")
    );
    assert!(queue.is_empty() && batch(&mut queue).is_none());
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
    while let Some(next) = batch(&mut queue) {
        batches.push(next);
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
        assert!(queue.is_held() && batch(&mut queue).is_none());
        assert_eq!(waiting(&queue), ["next"]);
        queue.resume();
        assert_eq!(batch(&mut queue).as_deref(), Some("next"));
    }
    let mut empty = PromptQueue::default();
    empty.hold();
    add(&mut empty, "typed after the error").unwrap();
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
    assert_eq!(batch(&mut queue).as_deref(), Some("c\n\na\n\nb"));
    add(&mut queue, "later").unwrap();
    queue.stopped();
    assert!(queue.is_held(), "a later stop holds again");
}

#[test]
fn a_sent_batch_clears_a_pending_send_now() {
    let mut queue = queue(&["a", "b"]);
    queue.send_now(1);
    assert_eq!(batch(&mut queue).as_deref(), Some("b\n\na"));
    add(&mut queue, "c").unwrap();
    queue.stopped();
    assert!(queue.is_held());
}

#[test]
fn edit_and_remove_take_one_message_and_keep_the_draft() {
    let mut queue = queue(&["a", "b", "c"]);
    let mut draft = "typed".to_owned();
    assert!(queue.edit(1, &mut draft).is_some());
    assert_eq!(draft, "b\n\ntyped");
    assert_eq!(queue.remove(0).map(|q| q.text).as_deref(), Some("a"));
    assert!(queue.edit(5, &mut draft).is_none());
    queue.hold();
    queue.remove(0);
    assert!(queue.is_empty() && !queue.is_held());
    add(&mut queue, "again").unwrap();
    assert_eq!(batch(&mut queue).as_deref(), Some("again"));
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
fn up_brings_back_the_last_waiting_message_or_else_the_last_sent() {
    let mut queue = queue(&["a", "b"]);
    queue.sent(Queued::text("earlier"));
    let mut draft = String::new();
    assert!(queue.recall(&mut draft).is_some());
    assert_eq!((draft.as_str(), queue.len()), ("b", 1));
    let mut queue = PromptQueue::default();
    let mut draft = String::new();
    assert!(queue.recall(&mut draft).is_none());
    queue.sent(Queued::text("earlier"));
    assert!(queue.recall(&mut draft).is_some() && draft == "earlier");
}

#[test]
fn each_session_keeps_its_own_queue_and_hold() {
    let mut queue = queue(&["for one"]);
    queue.hold();
    queue.park(Some("one"), Some("two"));
    assert!(queue.is_empty());
    add(&mut queue, "for two").unwrap();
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

#[test]
fn a_message_keeps_its_attachments_and_a_joined_batch_merges_them_by_label_up_to_the_bound() {
    let mut queue = PromptQueue::default();
    assert!(queue.push(carrying("a", &["x.rs", "y.rs"])).is_ok());
    assert!(queue.push(carrying("b", &["y.rs", "z.rs"])).is_ok());
    assert_eq!(queue.iter().map(|(_, n)| n).collect::<Vec<_>>(), [2, 2]);
    let joined = queue.next_batch().unwrap();
    assert_eq!(joined.text, "a\n\nb");
    let labels: Vec<&str> = joined.attachments.iter().map(Attachment::label).collect();
    assert_eq!(labels, ["x.rs", "y.rs", "z.rs"]);

    let many: Vec<String> = (0..MAX_ATTACHMENTS).map(|i| format!("f{i}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert!(queue.push(carrying("full", &many)).is_ok());
    assert!(queue.push(carrying("next", &["extra"])).is_ok());
    let first = queue.next_batch().unwrap();
    assert_eq!(
        (first.text.as_str(), first.attachments.len()),
        ("full", MAX_ATTACHMENTS)
    );
    let second = queue.next_batch().unwrap();
    assert_eq!(
        second.text, "next",
        "what would overflow goes in the next batch"
    );
}

#[test]
fn a_failed_compaction_holds_later_messages_until_resume_or_a_compaction_that_works() {
    let mut queue = PromptQueue::default();
    queue.compaction_ended(true);
    add(&mut queue, "after the failure").unwrap();
    assert!(queue.is_held() && queue.compaction_failed());
    assert!(batch(&mut queue).is_none());
    queue.compaction_ended(false);
    assert!(!queue.compaction_failed());
    assert_eq!(batch(&mut queue).as_deref(), Some("after the failure"));
    queue.compaction_ended(true);
    add(&mut queue, "again").unwrap();
    queue.resume();
    assert_eq!(batch(&mut queue).as_deref(), Some("again"));
}

#[test]
fn editing_or_restoring_gives_the_attachments_back() {
    let mut queue = PromptQueue::default();
    assert!(queue.push(carrying("a", &["x.rs"])).is_ok());
    assert!(queue.push(carrying("b", &["y.rs"])).is_ok());
    let mut draft = String::new();
    let back = queue.edit(1, &mut draft).unwrap();
    assert_eq!((draft.as_str(), back.len()), ("b", 1));
    let mut draft = String::new();
    let rest = queue.restore_into(&mut draft);
    assert_eq!((draft.as_str(), rest[0].label()), ("a", "x.rs"));
}
