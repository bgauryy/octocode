use super::{Grant, RequestCap};

/// What `take` granted, as retries.
fn take(cap: &RequestCap, retries: u32) -> Option<u32> {
    cap.take(retries).map(|grant| grant.retries)
}

fn grant(retries: u32) -> Grant {
    Grant {
        retries,
        past: false,
    }
}

#[test]
fn a_send_takes_one_and_retries_only_past_the_ceiling() {
    let cap = RequestCap::held(3, 1);
    assert_eq!(RequestCap::ceiling(3, 1), 4);
    assert_eq!(take(&cap, 2), Some(1), "one retry fits past the ceiling");
    cap.settle(grant(1), 1);
    assert_eq!(cap.left(), 3, "the unused retry comes back");
    assert_eq!(take(&cap, 2), Some(1));
    cap.settle(grant(1), 2);
    assert_eq!(cap.left(), 1, "a used retry stays spent");
    assert_eq!(take(&cap, 2), Some(0), "no room past the ceiling is left");
    cap.settle(grant(0), 1);
    assert_eq!(take(&cap, 2), None, "a spent cap sends nothing");
}

#[test]
fn the_shared_retries_never_take_a_planned_send() {
    // Two planned requests sharing three retries: the first reserves its
    // share (two), spends them, and the second is still sent with the
    // one left.
    let cap = RequestCap::held(2, 3);
    assert_eq!(cap.room(), 3);
    assert_eq!(take(&cap, 3), Some(2));
    cap.settle(grant(2), 3);
    assert_eq!(cap.left(), 2, "the second planned send and one retry stay");
    assert_eq!(take(&cap, 3), Some(1), "the retry left is its");
    cap.settle(grant(1), 2);
    assert_eq!(take(&cap, 3), None, "the ceiling is spent");
    assert_eq!(
        RequestCap::ceiling(0, 3),
        0,
        "nothing to send, nothing to retry"
    );
}

#[test]
fn requests_in_flight_at_once_each_keep_a_retry() {
    // Three requests start before any settles: each reserves one of the
    // three retries, so a failure of any one is retried.
    let cap = RequestCap::held(3, 3);
    assert_eq!(
        [take(&cap, 3), take(&cap, 3), take(&cap, 3)],
        [Some(1), Some(1), Some(1)]
    );
    // A retry a send did not use comes back for a later one.
    cap.settle(grant(1), 1);
    assert_eq!(cap.left(), 1);
    cap.settle(grant(1), 1);
    cap.settle(grant(1), 1);
    assert_eq!(cap.left(), 3, "every unused retry is back");
}

#[test]
fn a_row_without_max_requests_still_sends_a_refusals_retry_counted() {
    // One planned request and no retry room: a refusal's long-window
    // retry the windows said could not happen is sent past the ceiling,
    // without transient retries, and counted; a capped row's is not.
    let implicit = RequestCap::implicit(1, 0);
    assert_eq!(take(&implicit, 3), Some(0));
    implicit.settle(grant(0), 1);
    let past = implicit.take(3).expect("sent past the ceiling");
    assert_eq!(past.retries, 0, "no transient retry past the room");
    implicit.settle(past, 1);
    assert_eq!(implicit.past(), 1);
    let capped = RequestCap::held(1, 0);
    assert_eq!(take(&capped, 3), Some(0));
    capped.settle(grant(0), 1);
    assert_eq!(take(&capped, 3), None, "maxRequests holds");
    assert_eq!(capped.past(), 0);
}

#[test]
fn a_send_that_never_left_gives_everything_back() {
    let cap = RequestCap::held(1, 1);
    assert_eq!(take(&cap, 3), Some(1));
    cap.settle(grant(1), 0);
    assert_eq!(cap.left(), 2);
}

#[tokio::test]
async fn a_waiter_observes_settlement_before_deciding_the_cap_is_spent() {
    for attempts in [1, 2] {
        let cap = RequestCap::held(1, 1);
        let first = cap.take(1).unwrap();
        let waiting = cap.acquire(1);
        tokio::pin!(waiting);
        assert!(futures_util::poll!(&mut waiting).is_pending());
        assert!(
            !cap.spent(),
            "an in-flight reservation can still return capacity"
        );
        cap.settle(first, attempts);
        match waiting.await {
            Some(grant) => {
                assert_eq!(attempts, 1);
                assert_eq!(grant.retries, 0);
                cap.settle(grant, 1);
            }
            None => assert_eq!(attempts, 2),
        }
        assert!(cap.spent());
    }
}

#[tokio::test]
async fn dropping_a_waiter_spends_no_capacity() {
    let cap = RequestCap::held(1, 1);
    let first = cap.take(1).unwrap();
    {
        let waiting = cap.acquire(1);
        tokio::pin!(waiting);
        assert!(futures_util::poll!(&mut waiting).is_pending());
    }
    cap.settle(first, 1);
    let last = cap
        .acquire(1)
        .await
        .expect("unused retry is still available");
    cap.settle(last, 1);
    assert!(cap.spent());
}
