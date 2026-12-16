use super::super::{Memo, MemoryBudget};
use super::*;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

/// A budget of its own: tests run in parallel and share no entries.
macro_rules! budget {
    () => {{
        fn limit() -> usize {
            1 << 20
        }
        static BUDGET: MemoryBudget = MemoryBudget::new(limit);
        &BUDGET
    }};
}

#[test]
fn a_reusable_memo_serves_and_keeps_nothing_under_bypass() {
    let memo: Memo<&'static str, u32> = Memo::new(budget!()).reusable();
    memo.insert("before", 1, 8, None);
    memo.insert("replaced", 1, 8, None);

    with_cache_bypass(true, || {
        assert!(
            memo.get("before").is_none(),
            "an earlier call's entry is not reused"
        );
        assert!(memo.get_with("before", |value, (), _| **value).is_none());
        assert!(!memo.charge("before", 1), "no entry to charge");
        let (value, kept) = memo.insert("during", 2, 8, None);
        assert_eq!(
            (*value, kept),
            (2, false),
            "the value is returned, not kept"
        );
        assert!(memo.get("during").is_none());
        let (_, kept) = memo.insert("replaced", 3, 8, None);
        assert!(!kept);
    });

    assert!(memo.get("during").is_none(), "the bypass stored nothing");
    assert!(
        memo.get("replaced").is_none(),
        "a bypassed insert drops the entry it would replace: no later call reads it stale"
    );
    assert_eq!(
        memo.get("before").map(|hit| *hit.value),
        Some(1),
        "outside the scope it serves again"
    );
}

#[test]
fn a_memo_that_does_not_opt_in_ignores_the_bypass() {
    let memo: Memo<&'static str, u32> = Memo::new(budget!());
    with_cache_bypass(true, || {
        let (_, kept) = memo.insert("page-2", 7, 8, None);
        assert!(kept);
    });
    with_cache_bypass(true, || {
        assert_eq!(memo.get("page-2").map(|hit| *hit.value), Some(7));
        assert!(memo.charge("page-2", 1));
    });
}

#[test]
fn the_scope_restores_the_previous_state() {
    assert!(!is_cache_bypassed());
    with_cache_bypass(true, || {
        assert!(is_cache_bypassed());
        with_cache_bypass(false, || assert!(!is_cache_bypassed()));
        assert!(is_cache_bypassed());
    });
    assert!(!is_cache_bypassed());
}

#[test]
fn carried_work_keeps_the_bypass_on_another_thread() {
    let memo: Memo<&'static str, u32> = Memo::new(budget!()).reusable();
    memo.insert("key", 1, 8, None);
    std::thread::scope(|threads| {
        let memo = &memo;
        let work = with_cache_bypass(true, || {
            crate::notice::carried(move || (is_cache_bypassed(), memo.get("key").is_some()))
        });
        let (bypassed, hit) = threads.spawn(work).join().expect("thread");
        assert!(bypassed, "the worker runs in its caller's bypass scope");
        assert!(!hit, "the worker reuses nothing");

        let unbypassed = crate::notice::carried(move || memo.get("key").is_some());
        assert!(threads.spawn(unbypassed).join().expect("thread"));
    });
}

#[test]
fn a_scoped_future_is_bypassed_only_while_polled() {
    let mut future = pin!(scope_cache_bypass(true, async {
        let first = is_cache_bypassed();
        YieldOnce(false).await;
        (first, is_cache_bypassed())
    }));
    let mut context = Context::from_waker(Waker::noop());
    assert!(future.as_mut().poll(&mut context).is_pending());
    assert!(
        !is_cache_bypassed(),
        "the thread is not bypassed between polls"
    );
    assert_eq!(
        future.as_mut().poll(&mut context),
        Poll::Ready((true, true))
    );
    assert!(!is_cache_bypassed());
}

/// Pending once, then ready.
struct YieldOnce(bool);

impl Future for YieldOnce {
    type Output = ();
    fn poll(mut self: std::pin::Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            Poll::Ready(())
        } else {
            self.0 = true;
            context.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

/// Two calls in flight on the same worker threads, one bypassed and one not,
/// never see each other's state, before or after an await, nor on the
/// blocking threads their work is carried to.
#[test]
fn concurrent_calls_keep_their_own_bypass_state() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let calls = (0..32).map(|call| {
            let bypass = call % 2 == 0;
            tokio::spawn(scope_cache_bypass(bypass, async move {
                for _ in 0..16 {
                    assert_eq!(is_cache_bypassed(), bypass);
                    tokio::task::yield_now().await;
                    let carried = crate::notice::carried(is_cache_bypassed);
                    let on_blocking = tokio::task::spawn_blocking(carried).await.expect("join");
                    assert_eq!(on_blocking, bypass);
                    assert_eq!(is_cache_bypassed(), bypass);
                }
            }))
        });
        for call in calls.collect::<Vec<_>>() {
            call.await.expect("call");
        }
        assert!(!is_cache_bypassed(), "the spawning task was never bypassed");
    });
}
