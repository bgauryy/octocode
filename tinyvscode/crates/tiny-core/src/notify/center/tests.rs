//! Posting, replacing, queueing, clicking and the history.

use std::time::Duration;

use super::super::tests_support::{FakeStore, LIMITS, info, keys};
use super::super::{
    Button, Center, Clicked, Level, Limits, NEVER_BUTTON, NeverStore, Notification, Source,
};

#[test]
fn replace_by_key_keeps_one_entry_in_place() {
    let store = FakeStore::default();
    let mut center = Center::new(LIMITS);
    center.post(info("a"), &store);
    center.post(info("b"), &store);
    let replaced = info("a").body("second");
    assert!(center.post(replaced.clone(), &store));

    assert_eq!(keys(&center), ["a", "b"]);
    assert_eq!(center.visible().next(), Some(&replaced));
    let a_in_history = center.history().filter(|r| r.notification.key == "a");
    assert_eq!(a_in_history.count(), 1);
    assert_eq!(
        center.history().next().map(|r| &r.notification),
        Some(&replaced)
    );
}

#[test]
fn overflow_queues_in_order_and_dismiss_promotes() {
    let store = FakeStore::default();
    let mut center = Center::new(LIMITS);
    let posted: Vec<String> = (0..LIMITS.visible + 2).map(|i| format!("n{i}")).collect();
    for key in &posted {
        center.post(info(key), &store);
    }
    assert_eq!(center.visible().len(), LIMITS.visible);
    assert_eq!(center.queued(), posted.len() - LIMITS.visible);
    assert_eq!(keys(&center), posted[..LIMITS.visible]);

    assert!(center.dismiss(&posted[0]));
    assert_eq!(keys(&center), posted[1..=LIMITS.visible]);
    assert_eq!(center.queued(), posted.len() - LIMITS.visible - 1);
    assert!(!center.dismiss(&posted[0]));
}

#[test]
fn replacing_a_queued_key_keeps_its_place_in_the_queue() {
    let store = FakeStore::default();
    let mut center = Center::new(LIMITS);
    for i in 0..=LIMITS.visible + 1 {
        center.post(info(&format!("n{i}")), &store);
    }
    let waiting = format!("n{}", LIMITS.visible);
    center.post(info(&waiting).body("new"), &store);
    center.dismiss("n0");
    assert_eq!(
        center.visible().last().map(|n| n.key.as_str()),
        Some(waiting.as_str())
    );
    assert_eq!(
        center.visible().last().and_then(|n| n.body.as_deref()),
        Some("new")
    );
}

#[test]
fn never_again_persists_across_a_new_center() {
    let mut store = FakeStore::default();
    let offer = || {
        info("offer")
            .button("install", "Install", true)
            .never("never.offer")
    };
    let mut center = Center::new(LIMITS);
    center.post(offer(), &store);
    let shown = center.visible().next().cloned();
    let never_buttons = shown
        .iter()
        .flat_map(|n| &n.buttons)
        .filter(|b| b.id == NEVER_BUTTON);
    assert_eq!(never_buttons.count(), 1, "offered once");
    // Posting again does not add a second one.
    center.post(offer(), &store);
    let count = center
        .visible()
        .flat_map(|n| &n.buttons)
        .filter(|b| b.id == NEVER_BUTTON);
    assert_eq!(count.count(), 1);

    let clicked = center.click("offer", NEVER_BUTTON, &mut store);
    assert_eq!(clicked.map(|c| c.button), Some(NEVER_BUTTON.to_owned()));
    assert_eq!(center.visible().len(), 0, "dismissed");
    assert!(store.get("never.offer"));

    let mut restarted = Center::new(LIMITS);
    assert!(!restarted.post(offer(), &store));
    assert_eq!(restarted.visible().len(), 0);
    assert_eq!(restarted.history().len(), 0);
    assert!(restarted.post(info("other"), &store));
}

#[test]
fn click_returns_the_button_and_dismisses() {
    let mut store = FakeStore::default();
    let mut center = Center::new(LIMITS);
    let source = Source::Plugin("prettier".into());
    center.post(
        Notification::new("save", "Save failed", Level::Error, source.clone())
            .button("retry", "Retry", true)
            .button("details", "Show details", false),
        &store,
    );
    assert_eq!(center.click("save", "missing", &mut store), None);
    assert_eq!(center.click("other", "retry", &mut store), None);
    assert_eq!(center.visible().len(), 1, "a miss changes nothing");

    let clicked = center.click("save", "details", &mut store);
    assert_eq!(
        clicked,
        Some(Clicked {
            key: "save".into(),
            button: "details".into(),
            source,
        })
    );
    assert_eq!(center.visible().len(), 0);
    assert!(store.0.is_empty(), "only the never button writes the store");
}

#[test]
fn history_is_bounded_newest_first() {
    let store = FakeStore::default();
    let mut center = Center::new(LIMITS);
    let posted: Vec<String> = (0..LIMITS.history + 3).map(|i| format!("n{i}")).collect();
    for key in &posted {
        center.post(info(key), &store);
    }
    let history: Vec<&str> = center
        .history()
        .map(|r| r.notification.key.as_str())
        .collect();
    let newest: Vec<&str> = posted
        .iter()
        .rev()
        .take(LIMITS.history)
        .map(String::as_str)
        .collect();
    assert_eq!(history, newest);
    assert_eq!(center.unread(), LIMITS.history);

    // A re-post moves its key to the top without a second entry.
    let oldest_kept = newest[LIMITS.history - 1];
    center.post(info(oldest_kept), &store);
    assert_eq!(center.history().len(), LIMITS.history);
    assert_eq!(
        center.history().next().map(|r| r.notification.key.as_str()),
        Some(oldest_kept)
    );

    let smaller = Limits {
        history: 2,
        ..LIMITS
    };
    center.set_limits(smaller);
    assert_eq!(center.history().len(), smaller.history);
    assert_eq!(center.unread(), smaller.history);
}

#[test]
fn record_keeps_history_and_unread_without_a_toast() {
    let store = FakeStore::default();
    let mut center = Center::new(LIMITS);
    assert!(center.record(info("socket"), &store));
    assert!(keys(&center).is_empty(), "no toast");
    assert_eq!(center.queued(), 0);
    assert_eq!(center.unread(), 1);
    assert_eq!(
        center.history().next().map(|r| r.notification.key.as_str()),
        Some("socket")
    );
    // The same key again replaces its history entry and stays one unread.
    assert!(center.record(info("socket"), &store));
    assert_eq!(center.history().len(), 1);
    assert_eq!(center.unread(), 1);
    let mut never = FakeStore::default();
    never.set("quiet");
    assert!(!center.record(info("other").never("quiet"), &never));
    assert_eq!(center.history().len(), 1);
}

#[test]
fn unread_counts_and_mark_read() {
    let store = FakeStore::default();
    let mut center = Center::new(LIMITS);
    center.post(info("a"), &store);
    center.post(info("b"), &store);
    assert_eq!(
        center.unread(),
        center.history().filter(|r| !r.read).count()
    );
    center.mark_read();
    assert_eq!(center.unread(), 0);
    assert!(center.history().all(|r| r.read));
    center.post(info("a"), &store);
    assert_eq!(center.unread(), 1);
    assert_eq!(
        center.unread(),
        center.history().filter(|r| !r.read).count()
    );
    center.clear_history();
    assert_eq!(center.history().len(), 0);
    assert_eq!(center.unread(), 0);
    assert_eq!(keys(&center), ["a", "b"], "active toasts stay visible");
}

#[test]
fn overflow_eviction_reports_actionable_prompts_without_losing_caller() {
    let store = FakeStore::default();
    let mut center = Center::new(Limits {
        visible: 1,
        expire_after: Duration::from_secs(10),
        history: 1,
    });
    // Slot 0 (visible): info toast
    center.post(info("v0"), &store);
    // Slot 1 (waiting): actionable agent prompt with buttons
    let mut prompt = Notification::new(
        "p1",
        "Allow run?",
        Level::Info,
        Source::Agent("claude".into()),
    );
    prompt.buttons.push(Button {
        id: "yes".into(),
        label: "Allow".into(),
        primary: true,
    });
    center.post(prompt, &store);
    assert!(center.take_evicted().is_empty());

    // Posting a third active toast overflows `cap = visible + history = 2` and evicts `p1`.
    center.post(info("p2"), &store);
    let evicted = center.take_evicted();
    assert_eq!(
        evicted,
        vec![("p1".to_owned(), Source::Agent("claude".into()))]
    );
    assert!(center.take_evicted().is_empty());
}

#[test]
fn evicted_backlog_stays_bounded_when_undrained() {
    let store = FakeStore::default();
    let mut center = Center::new(Limits {
        visible: 1,
        expire_after: Duration::from_secs(10),
        history: 4,
    });
    for i in 0..400 {
        let mut prompt = Notification::new(
            format!("prompt-{i}"),
            "Allow?",
            Level::Info,
            Source::Agent("claude".into()),
        );
        prompt.buttons.push(Button {
            id: "yes".into(),
            label: "Allow".into(),
            primary: true,
        });
        center.post(prompt, &store);
    }
    let evicted = center.take_evicted();
    assert!(
        !evicted.is_empty() && evicted.len() <= 256,
        "evicted backlog grew unbounded to {}",
        evicted.len()
    );
    assert_eq!(evicted.last().map(|(k, _)| k.as_str()), Some("prompt-395"));
}
