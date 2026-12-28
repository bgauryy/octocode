use super::*;
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::time::Instant;

const SHORT: Duration = Duration::from_millis(50);

/// Spin until the job is cancelled (or a safety cap elapses), counting
/// iterations in `ticks`; flags `exited` on return.
fn spin_until_cancelled(ticks: &AtomicUsize, exited: &AtomicBool) -> u32 {
    let cap = Instant::now() + Duration::from_secs(10);
    while !job_cancelled() && Instant::now() < cap {
        ticks.fetch_add(1, Ordering::Relaxed);
        std::thread::yield_now();
    }
    exited.store(true, Ordering::SeqCst);
    1
}

fn wait_for(flag: &AtomicBool, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if flag.load(Ordering::SeqCst) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    flag.load(Ordering::SeqCst)
}

#[test]
fn returns_the_job_result_on_a_large_stack_pool_thread() {
    let name = run_on_deep_stack(|| std::thread::current().name().map(str::to_owned));
    assert!(
        name.as_deref()
            .is_some_and(|n| n.starts_with("octocode-deep-stack-")),
        "{name:?}"
    );
    assert_eq!(run_on_deep_stack(|| 7_u32), 7);
}

/// A stopped caller: its flag rises after `after`.
fn stopped_after(after: Duration) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    let raise = Arc::clone(&flag);
    std::thread::spawn(move || {
        std::thread::sleep(after);
        raise.store(true, Ordering::SeqCst);
    });
    flag
}

/// No clock ends a job: one that outlasts the former 2 s per-file cut
/// still returns its result, so a slow machine reads the same facts.
#[test]
fn a_long_job_returns_its_result_without_a_clock() {
    let value = run_on_deep_stack(|| {
        std::thread::sleep(Duration::from_millis(2_100));
        9_u32
    });
    assert_eq!(value, 9);
}

#[test]
fn a_panicking_job_yields_default_and_keeps_the_pool_alive() {
    let value: u32 = run_on_deep_stack(|| panic!("boom"));
    assert_eq!(value, 0);
    assert_eq!(run_on_deep_stack(|| 3_u32), 3);
}

#[test]
fn a_panicking_stop_scope_restores_its_parent() {
    let outer = Arc::new(AtomicBool::new(false));
    let inner = Arc::new(AtomicBool::new(true));
    assert!(current_stop().is_none());
    while_stoppable(&outer, || {
        let result = catch_unwind(AssertUnwindSafe(|| {
            while_stoppable(&inner, || panic!("stopped work panicked"));
        }));
        assert!(result.is_err());
        let restored = current_stop().expect("outer scope remains installed");
        assert!(Arc::ptr_eq(&restored, &outer));
        assert!(!caller_stopped());
    });
    assert!(current_stop().is_none());
}

#[test]
fn already_stopped_work_never_starts_a_deep_stack_job() {
    let stopped = Arc::new(AtomicBool::new(true));
    let started = Arc::new(AtomicBool::new(false));
    let observed = Arc::clone(&started);
    let value = while_stoppable(&stopped, || {
        run_on_deep_stack(move || {
            observed.store(true, Ordering::SeqCst);
            7_u32
        })
    });
    assert_eq!(value, 0);
    assert!(!started.load(Ordering::SeqCst));
}

#[test]
fn a_cancelled_job_never_starts_nested_work() {
    let started = Arc::new(AtomicBool::new(false));
    let observed = Arc::clone(&started);
    let value = run_on_deep_stack(move || {
        run_as_cancelled_job(|| {
            run_on_deep_stack(move || {
                observed.store(true, Ordering::SeqCst);
                7_u32
            })
        })
    });
    assert_eq!(value, 0);
    assert!(!started.load(Ordering::SeqCst));
}

#[test]
fn a_job_of_stopped_work_is_cancelled_and_actually_stops() {
    // Other tests share the pool; a job still queued when its caller
    // gives up is skipped (never ticks). Retry until one actually ran.
    for _ in 0..50 {
        let ticks = Arc::new(AtomicUsize::new(0));
        let exited = Arc::new(AtomicBool::new(false));
        let (t, e) = (Arc::clone(&ticks), Arc::clone(&exited));
        let stopped = stopped_after(SHORT);
        let value = while_stoppable(&stopped, || {
            run_on_deep_stack(move || spin_until_cancelled(&t, &e))
        });
        assert_eq!(value, 0, "a stopped call returns the default");
        if !wait_for(&exited, Duration::from_secs(2)) {
            assert_eq!(
                ticks.load(Ordering::Relaxed),
                0,
                "a started worker must observe cancellation and exit"
            );
            continue;
        }
        let settled = ticks.load(Ordering::Relaxed);
        std::thread::sleep(SHORT);
        assert_eq!(
            ticks.load(Ordering::Relaxed),
            settled,
            "no CPU burned after cancel"
        );
        return;
    }
    panic!("the job never got a pool thread");
}

#[test]
fn concurrent_stopped_jobs_never_exceed_the_pool_size() {
    let threads_seen = Arc::new(Mutex::new(HashSet::new()));
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let callers = pool_threads() * 4;
    std::thread::scope(|scope| {
        for _ in 0..callers {
            let (seen, running, peak) = (
                Arc::clone(&threads_seen),
                Arc::clone(&running),
                Arc::clone(&peak),
            );
            scope.spawn(move || {
                let stopped = stopped_after(SHORT);
                while_stoppable(&stopped, || {
                    run_on_deep_stack(move || {
                        if let Ok(mut seen) = seen.lock() {
                            seen.insert(std::thread::current().id());
                        }
                        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(now, Ordering::SeqCst);
                        let (ticks, exited) = (AtomicUsize::new(0), AtomicBool::new(false));
                        spin_until_cancelled(&ticks, &exited);
                        running.fetch_sub(1, Ordering::SeqCst);
                        1_u32
                    })
                })
            });
        }
    });
    let distinct = threads_seen.lock().map_or(usize::MAX, |seen| seen.len());
    assert!(distinct <= pool_threads(), "{distinct} worker threads");
    assert!(peak.load(Ordering::SeqCst) <= pool_threads());
}

#[test]
fn nested_deep_stack_calls_run_inline_instead_of_deadlocking() {
    let value = run_on_deep_stack(|| run_on_deep_stack(|| 5_u32) + 1);
    assert_eq!(value, 6);
}

#[test]
fn run_parallel_on_deep_stack_propagates_notices_and_inline_job_cancellation() {
    let workers = crate::cpu::host_cores().min(pool_threads()).max(1);
    let scope = octocode_io::notice::Scope::default();
    let stopped = Arc::new(AtomicBool::new(false));
    let skipped_when_stopped = AtomicBool::new(false);

    {
        let _entered = scope.enter();
        while_stoppable(&stopped, || {
            run_parallel_on_deep_stack(workers, |idx| {
                assert!(
                    std::thread::current()
                        .name()
                        .is_some_and(|n| n.starts_with("octocode-deep-stack-"))
                );
                if idx == 0 {
                    octocode_io::notice::raise(
                        "deep-stack-parallel-test",
                        "deep-stack worker notice",
                    );
                    stopped.store(true, Ordering::SeqCst);
                    let out = run_on_deep_stack(|| 42usize);
                    skipped_when_stopped.store(out == 0, Ordering::SeqCst);
                }
            });
        });
    }

    assert_eq!(scope.notices(), vec!["deep-stack worker notice".to_owned()]);
    assert!(
        skipped_when_stopped.load(Ordering::SeqCst),
        "already-stopped caller scope on deep_stack must skip inline run_on_deep_stack"
    );

    // Also verify mid-job cancellation while running inline on deep_stack under while_stoppable.
    let mid_stop = Arc::new(AtomicBool::new(false));
    let observed_mid_cancel = AtomicBool::new(false);
    while_stoppable(&mid_stop, || {
        run_parallel_on_deep_stack(1, |_| {
            let stop_ref = Arc::clone(&mid_stop);
            let cancelled = run_on_deep_stack(move || {
                assert!(!job_cancelled());
                stop_ref.store(true, Ordering::SeqCst);
                job_cancelled()
            });
            observed_mid_cancel.store(cancelled, Ordering::SeqCst);
        });
    });
    assert!(
        observed_mid_cancel.load(Ordering::SeqCst),
        "inline run_on_deep_stack must inherit while_stoppable flag into job_cancelled()"
    );
}

/// Work is on a deep stack only on a pool worker; there a job may run in
/// place, borrowing its input, and off the pool it is not run at all.
#[test]
fn a_job_runs_in_place_only_on_a_deep_stack_worker() {
    assert!(!on_deep_stack(), "a test thread is no deep-stack worker");
    let mut ran = false;
    assert_eq!(run_here_on_deep_stack(|| ran = true), None);
    assert!(!ran, "off the pool the job is left to the caller");

    let on_pool = run_on_deep_stack(|| {
        let text = String::from("borrowed");
        let borrowed = text.as_str();
        on_deep_stack()
            && run_here_on_deep_stack(|| borrowed.as_ptr().addr()) == Some(text.as_ptr().addr())
    });
    assert!(
        on_pool,
        "a pool job is on a deep stack and runs nested work in place"
    );
}

/// Nested work run in place keeps what a nested job has: a panic is
/// contained and the outer job's cancel stops it before it starts.
#[test]
fn work_run_in_place_is_contained_and_honors_the_outer_cancel() {
    let contained =
        run_on_deep_stack(|| run_here_on_deep_stack(|| -> u8 { panic!("nested") }) == Some(0));
    assert!(contained, "a nested panic answers the default");
    let skipped = run_on_deep_stack(|| {
        run_as_cancelled_job(|| {
            let mut ran = false;
            let answer = run_here_on_deep_stack(|| {
                ran = true;
                1_u8
            });
            answer == Some(0) && !ran
        })
    });
    assert!(skipped, "a cancelled job starts no nested work");
}

#[test]
fn stopped_reflects_both_caller_stopped_and_job_cancelled() {
    assert!(!stopped());
    let flag = Arc::new(AtomicBool::new(false));
    while_stoppable(&flag, || {
        assert!(!stopped());
        flag.store(true, Ordering::SeqCst);
        assert!(stopped());
    });
    assert!(!stopped());
    let inside_cancelled = run_as_cancelled_job(stopped);
    assert!(inside_cancelled);
}
