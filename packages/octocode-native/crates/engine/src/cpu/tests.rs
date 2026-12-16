use super::*;

/// k computing calls each take `cores / k`, so together they never take
/// more than the cores (or one thread each, when there are more calls
/// than cores); a call that ends returns its share.
#[test]
fn computing_calls_split_the_cores_and_never_exceed_them() {
    let budget = CpuBudget::new(12);
    assert_eq!(budget.share(), 12, "no call: a fan-out takes every core");
    for calls in 1..=30 {
        let guards = (0..calls).map(|_| budget.enter()).collect::<Vec<_>>();
        let share = budget.share();
        assert!(share >= 1);
        assert!(
            share * calls <= budget.cores().max(calls),
            "{calls} calls of {share} threads"
        );
        drop(guards);
        assert_eq!(budget.share(), 12, "every share returned");
    }
    assert_eq!(
        CpuBudget::new(0).share(),
        1,
        "an unknown host runs one thread"
    );
}

#[test]
fn twenty_calls_reuse_persistent_thread_scratch_and_recover_after_worker_panic() {
    use crate::memory::{Region, current_thread_scratch_id, current_thread_scratch_in_use};
    use std::collections::HashSet;

    let cores = host_cores();
    let workers = cores.clamp(1, 6);
    let payload = [42_u8; 4096];

    // Warm all pool workers once so calls 1..=20 measure steady-state reuse.
    let warm_ids = Mutex::new(HashSet::new());
    run_parallel(cores, |_| {
        Region::with_thread_read(&payload[..], payload.len(), &|| Ok(()), |bytes, eof| {
            assert!(eof);
            assert_eq!(bytes.len(), payload.len());
            if let Some(id) = current_thread_scratch_id() {
                warm_ids.lock().expect("warm_ids").insert(id);
            }
            Ok(())
        })
        .expect("warm read");
    })
    .expect("warm run_parallel");
    let warm_set = warm_ids.into_inner().expect("warm_ids");
    assert!(
        warm_set.len() <= cores,
        "warmed {} scratch regions (> {cores} host cores)",
        warm_set.len()
    );

    // V4: 20 consecutive calls reuse persistent THREAD_SCRATCH (0 new allocations).
    let seen_ids = Mutex::new(HashSet::new());
    for call in 0..20 {
        let _computing = host().enter();
        let out = run_parallel(workers, |idx| {
            if cores > 1 && workers > 1 {
                assert!(on_pool_thread(), "worker {idx} must run on CpuPool");
            }
            Region::with_thread_read(&payload[..], payload.len(), &|| Ok(()), |bytes, eof| {
                assert!(eof);
                assert_eq!(bytes, &payload[..]);
                let id = current_thread_scratch_id().expect("scratch id");
                seen_ids.lock().expect("seen_ids").insert(id);
                Ok(call + idx)
            })
            .expect("scratch read")
        })
        .expect("call must succeed");
        assert_eq!(out.len(), workers);
    }
    let seen_set = seen_ids.into_inner().expect("seen_ids");
    assert!(
        seen_set.len() <= cores,
        "20 calls observed {} scratch regions (> {cores} host cores)",
        seen_set.len()
    );
    let all_known: HashSet<u64> = warm_set.union(&seen_set).copied().collect();
    assert!(
        all_known.len() <= cores,
        "total distinct worker scratch regions {} exceeded {cores} host cores",
        all_known.len()
    );

    // G4 Invariant 2: Inject a worker panic WHILE borrowing THREAD_SCRATCH and
    // holding a CpuBudget Computing guard.
    let panic_result = {
        let _computing = host().enter();
        run_parallel(workers, |idx| {
            Region::with_thread_read(&payload[..], payload.len(), &|| Ok(()), |bytes, _eof| {
                assert_eq!(bytes.len(), payload.len());
                assert!(current_thread_scratch_in_use());
                if idx == 0 {
                    panic!("injected scratch panic");
                }
                Ok(idx)
            })
            .expect("read")
        })
    };
    assert!(
        panic_result.is_err(),
        "panicking worker closure must isolate to Err(WorkerPanic)"
    );
    assert_eq!(
        panic_result.expect_err("panic").to_string(),
        "worker panicked"
    );

    // Call 21: Every worker thread's THREAD_SCRATCH borrow is reset, reuses the
    // exact existing mappings (0 new mmaps), and CpuBudget has 0 leaked slots.
    let post_panic_ids = Mutex::new(HashSet::new());
    let call_21 = run_parallel(cores, |idx| {
        assert!(
            !current_thread_scratch_in_use(),
            "worker {idx} scratch remained marked in_use after panic"
        );
        Region::with_thread_read(&payload[..], payload.len(), &|| Ok(()), |bytes, eof| {
            assert!(eof);
            assert_eq!(bytes, &payload[..]);
            let id = current_thread_scratch_id().expect("scratch id");
            post_panic_ids.lock().expect("post_panic_ids").insert(id);
            Ok(idx * 2)
        })
        .expect("call 21 scratch read")
    })
    .expect("call 21 must succeed after worker panic");
    assert_eq!(call_21.len(), cores);
    let after_panic = post_panic_ids.into_inner().expect("post_panic_ids");
    let combined: HashSet<u64> = all_known.union(&after_panic).copied().collect();
    assert!(
        combined.len() <= cores,
        "post-panic call 21 allocated extra scratch regions: {} > {cores}",
        combined.len()
    );
}

#[test]
fn run_parallel_carries_notices_result_notes_and_stoppable_cancellation() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    let workers = host_cores().clamp(1, 4);
    let notice_scope = octocode_io::notice::Scope::default();
    let result_notes = octocode_io::notice::ResultNotes::default();
    let stop_flag = Arc::new(AtomicBool::new(false));

    let stopped_before = {
        let _in_scope = notice_scope.enter();
        let _in_notes = result_notes.enter();
        crate::deep_stack::while_stoppable(&stop_flag, || {
            run_parallel(workers, |idx| {
                let inherited = crate::deep_stack::current_stop().expect("stop flag carried");
                assert!(Arc::ptr_eq(&inherited, &stop_flag));
                if idx == 0 {
                    octocode_io::notice::raise("cpu-pool-scope-test", "stderr notice from worker");
                    octocode_io::notice::raise_in_result(
                        "cpu-pool-result-test",
                        "result warning from worker",
                    );
                }
                crate::deep_stack::caller_stopped()
            })
            .expect("run_parallel")
        })
    };
    assert!(stopped_before.into_iter().all(|stopped| !stopped));
    assert_eq!(
        notice_scope.notices(),
        vec!["stderr notice from worker".to_owned()]
    );
    assert_eq!(
        result_notes.take(),
        vec!["result warning from worker".to_owned()]
    );

    stop_flag.store(true, Ordering::Relaxed);
    let stopped_after = crate::deep_stack::while_stoppable(&stop_flag, || {
        run_parallel(workers, |_| crate::deep_stack::caller_stopped()).expect("run_parallel")
    });
    assert!(stopped_after.into_iter().all(|stopped| stopped));
}

#[test]
fn nested_run_parallel_completes_cooperatively_without_deadlock() {
    let cores = host_cores();
    let outer = cores.max(1);
    let inner = cores.max(1);
    let active = AtomicUsize::new(0);
    let peak = AtomicUsize::new(0);

    let totals = run_parallel(outer, |outer_idx| {
        run_parallel(inner, |inner_idx| {
            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now, Ordering::SeqCst);
            std::thread::yield_now();
            active.fetch_sub(1, Ordering::SeqCst);
            outer_idx * 100 + inner_idx
        })
        .expect("inner run_parallel")
        .into_iter()
        .sum::<usize>()
    })
    .expect("outer run_parallel");

    let expected: usize = (0..outer)
        .map(|o| (0..inner).map(|i| o * 100 + i).sum::<usize>())
        .sum();
    assert_eq!(totals.into_iter().sum::<usize>(), expected);
    assert!(
        peak.load(Ordering::SeqCst) <= cores,
        "peak concurrent tasks {} exceeded {cores} host cores",
        peak.load(Ordering::SeqCst)
    );
}

/// `storage.cache = false`: every pool worker runs in its caller's
/// cache-bypass scope, and a worker of an unbypassed caller is not bypassed
/// by an earlier caller's state.
#[test]
fn run_parallel_carries_the_cache_bypass_scope() {
    use octocode_io::memo::{is_cache_bypassed, with_cache_bypass};
    let workers = host_cores().clamp(2, 4);
    for bypass in [true, false, true] {
        let seen = with_cache_bypass(bypass, || {
            run_parallel(workers, |_| is_cache_bypassed()).expect("run_parallel")
        });
        assert!(
            seen.iter().all(|&worker| worker == bypass),
            "{bypass}: {seen:?}"
        );
    }
}

/// Every parallel run sizes itself from the core count: the system is asked
/// once per process, whatever the number of runs.
#[test]
fn the_core_count_is_read_from_the_system_once() {
    let first = host_cores();
    for _ in 0..8 {
        assert_eq!(host_cores(), first);
    }
    assert_eq!(HOST_CORE_READS.load(Ordering::Relaxed), 1);
}
