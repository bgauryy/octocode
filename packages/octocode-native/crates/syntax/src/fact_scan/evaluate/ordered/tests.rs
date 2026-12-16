use super::*;

/// However the workers interleave, what comes back is a prefix, in order.
#[test]
fn a_stop_inside_a_chunk_leaves_a_contiguous_prefix() {
    let entries = (0..2_000).collect::<Vec<usize>>();
    let done = AtomicUsize::new(0);
    let results =
        in_walk_order::<_, _, ()>(&entries, &|| done.load(Ordering::Relaxed) >= 100, |entry| {
            done.fetch_add(1, Ordering::Relaxed);
            Ok(*entry)
        })
        .expect("no error");
    assert!(
        results.len() >= 100 && results.len() < entries.len(),
        "{}",
        results.len()
    );
    assert_eq!(results, entries[..results.len()]);
}

#[test]
fn the_first_entry_always_starts() {
    let results = in_walk_order::<_, _, ()>(&[7, 8, 9], &|| true, |entry| Ok(*entry));
    assert_eq!(results, Ok(vec![7]));
}

/// Workers racing for the first entry while the scan is already held:
/// only one of them starts it (once, two read it unclaimed and started
/// the first two).
#[test]
fn the_first_entry_starts_alone_however_workers_race() {
    let entries = (0..64).collect::<Vec<usize>>();
    for _ in 0..2_000 {
        let results = in_walk_order::<_, _, ()>(&entries, &|| true, |entry| Ok(*entry));
        assert_eq!(results, Ok(vec![0]));
    }
}

#[test]
fn with_no_stop_every_entry_comes_back_in_order() {
    let entries = (0..500).collect::<Vec<usize>>();
    let results = in_walk_order::<_, _, ()>(&entries, &|| false, |entry| Ok(*entry));
    assert_eq!(results, Ok(entries));
}

#[test]
fn the_first_error_by_walk_order_wins() {
    let entries = (0..64).collect::<Vec<usize>>();
    let results = in_walk_order(&entries, &|| false, |entry| {
        if *entry >= 3 { Err(*entry) } else { Ok(*entry) }
    });
    assert_eq!(results, Err(3));
}

/// A chunk nothing stops inside is claimed largest first, walk order among
/// equals, and an unknown size counts as empty.
#[test]
fn an_unheld_chunk_is_claimed_largest_first() {
    let order = largest_first([Some(10), None, Some(900), Some(10), Some(40)].into_iter());
    assert_eq!(order, vec![2, 4, 0, 3, 1]);
}

/// Claimed in any order, every entry runs once and the results come back in
/// walk order.
#[test]
fn claimed_out_of_order_every_entry_comes_back_in_walk_order() {
    let entries = (0..300).collect::<Vec<usize>>();
    let order = largest_first(entries.iter().map(|entry| Some(*entry as u64)));
    let claimed = Mutex::new(Vec::new());
    let results = in_claim_order::<_, _, ()>(&entries, &order, |entry| {
        claimed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(*entry);
        Ok(*entry)
    });
    assert_eq!(results, Ok(entries.clone()));
    let mut claimed = claimed.into_inner().expect("not poisoned");
    claimed.sort_unstable();
    assert_eq!(claimed, entries, "every entry ran once");
}

/// Claimed largest first, the first error is still the first by walk order:
/// every entry before a failed one runs, so an earlier failure is found.
#[test]
fn claimed_out_of_order_the_first_error_by_walk_order_wins() {
    let entries = (0..64).collect::<Vec<usize>>();
    let order = largest_first(entries.iter().map(|entry| Some(*entry as u64)));
    for _ in 0..200 {
        let results = in_claim_order(&entries, &order, |entry| {
            if *entry >= 3 { Err(*entry) } else { Ok(*entry) }
        });
        assert_eq!(results, Err(3));
    }
}

/// A panic in the work ends the watcher too: the panic comes back to the
/// caller instead of the scope waiting forever for a watcher told nothing.
#[test]
fn a_panicking_work_still_ends_the_watcher() {
    let stopped = std::sync::Arc::new(AtomicBool::new(false));
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        watch_stop(&|| false, &stopped, &|| -> () {
            std::panic::resume_unwind(Box::new("work unwound"))
        });
    }));
    assert!(unwound.is_err());
    assert!(!stopped.load(Ordering::Relaxed));
}

/// Ten fast chunks wake the `watch_stop` watcher via `Done::drop`'s
/// `Condvar::notify_all()` without expiring any `STOP_POLL` wait slice.
#[test]
fn watch_stop_joins_ten_fast_chunks_without_poll_stalls() {
    const CHUNKS: usize = 10;
    let stopped = std::sync::Arc::new(AtomicBool::new(false));
    let polls = AtomicUsize::new(0);

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum PollPhase {
        Waiting,
        Seen,
    }

    let mut timeouts = 0;
    for _ in 0..CHUNKS {
        let polled = (Mutex::new(PollPhase::Waiting), Condvar::new());
        let ((), chunk_timeouts) = watch_stop_with_timeouts(
            &|| {
                polls.fetch_add(1, Ordering::Relaxed);
                let (seen, ready) = &polled;
                let mut phase = seen.lock().expect("lock");
                if *phase == PollPhase::Waiting {
                    *phase = PollPhase::Seen;
                    ready.notify_all();
                }
                false
            },
            &stopped,
            &|| {
                let (seen, ready) = &polled;
                let mut phase = seen.lock().expect("lock");
                while *phase == PollPhase::Waiting {
                    phase = ready.wait(phase).expect("wait");
                }
            },
        );
        timeouts += chunk_timeouts;
    }
    assert_eq!(
        polls.load(Ordering::Relaxed),
        CHUNKS,
        "each fast chunk should poll stop once before Done::drop wakes the watcher"
    );
    assert_eq!(
        timeouts, 0,
        "fast chunks must wake via Done::drop notify_all without expiring STOP_POLL ({timeouts} timeouts)"
    );
    assert!(!stopped.load(Ordering::Relaxed));
}

#[test]
fn watch_stop_raises_stopped_once_cancel_turns_true() {
    let cancel = AtomicBool::new(false);
    let stopped = std::sync::Arc::new(AtomicBool::new(false));
    let seen = watch_stop(&|| cancel.load(Ordering::Acquire), &stopped, &|| {
        cancel.store(true, Ordering::Release);
        let deadline = std::time::Instant::now() + STOP_POLL * 25;
        while !stopped.load(Ordering::Relaxed) && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        stopped.load(Ordering::Relaxed)
    });
    assert!(seen, "watcher must raise stopped once cancel turns true");
}

#[test]
fn in_walk_order_runs_on_deep_stack_within_cpu_budget_share() {
    let cores = octocode_engine::cpu::host_cores();
    let busy = (0..cores * 2)
        .map(|_| octocode_engine::cpu::host().enter())
        .collect::<Vec<_>>();
    assert_eq!(octocode_engine::cpu::host().share(), 1);

    let entries = (0..32).collect::<Vec<usize>>();
    let seen_threads = Mutex::new(std::collections::HashSet::new());
    let non_deep_stack = AtomicBool::new(false);
    let results = in_walk_order::<_, _, ()>(&entries, &|| false, |entry| {
        let current = std::thread::current();
        if !current
            .name()
            .is_some_and(|name| name.starts_with("octocode-deep-stack-"))
        {
            non_deep_stack.store(true, Ordering::Relaxed);
        }
        seen_threads.lock().expect("lock").insert(current.id());
        Ok(*entry * 3)
    })
    .expect("in_walk_order");
    drop(busy);

    assert_eq!(results, entries.iter().map(|n| n * 3).collect::<Vec<_>>());
    assert!(
        !non_deep_stack.load(Ordering::Relaxed),
        "in_walk_order workers must run directly on octocode-deep-stack-* threads"
    );
    let distinct = seen_threads.into_inner().expect("threads").len();
    assert_eq!(
        distinct, 1,
        "with cpu::host().share() == 1, in_walk_order must use 1 worker thread (used {distinct})"
    );
}
