use super::Region;

/// A reader that gives at most `step` bytes a call, as a pipe or a slow
/// file does.
struct Trickle<'a> {
    bytes: &'a [u8],
    step: usize,
}

impl std::io::Read for Trickle<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let take = buf.len().min(self.step).min(self.bytes.len());
        buf[..take].copy_from_slice(&self.bytes[..take]);
        self.bytes = &self.bytes[take..];
        Ok(take)
    }
}

#[test]
fn a_region_read_holds_what_the_reader_gave_up_to_its_length() {
    let source: Vec<u8> = (0..10_000u32).map(|n| (n % 251) as u8).collect();
    let go = || Ok(());
    let (whole, filled) = Region::read_from(
        Trickle {
            bytes: &source,
            step: 333,
        },
        source.len(),
        &go,
    )
    .expect("read");
    assert_eq!(&whole.as_slice()[..filled], &source[..]);

    // A reader that ends early: the count says how much it gave.
    let (short, filled) = Region::read_from(&source[..100], source.len(), &go).expect("read");
    assert_eq!(filled, 100);
    assert_eq!(&short.as_slice()[..filled], &source[..100]);

    // A longer reader: only `len` bytes are taken.
    let (start, filled) = Region::read_from(&source[..], 64, &go).expect("read");
    assert_eq!((filled, start.as_slice()), (64, &source[..64]));

    let (empty, filled) = Region::read_from(&source[..], 0, &go).expect("read");
    assert_eq!((filled, empty.as_slice().len()), (0, 0));
}

#[test]
fn a_stopped_region_read_ends_with_the_callers_error() {
    let source = vec![7u8; 1024];
    let stop = || Err(std::io::Error::other("stopped"));
    let Err(error) = Region::read_from(&source[..], source.len(), &stop) else {
        panic!("a stopped read ends");
    };
    assert_eq!(error.to_string(), "stopped");
}

#[test]
fn byte_admission_relieves_only_after_threshold_bytes_are_actually_released() {
    use super::{ByteAdmission, RELIEF_THRESHOLD_BYTES, THREAD_SCRATCH_BYTES};

    // Even under a small gate limit (< 128 MiB, where limit / 8 < 16 MiB),
    // sub-threshold (< 512 KiB) transient admissions must never trigger relief.
    let small_gate = ByteAdmission::new(|| 4 * 1024 * 1024);
    for _ in 0..8 {
        let ticket = small_gate
            .acquire(THREAD_SCRATCH_BYTES / 2, &|| false)
            .expect("admitted");
        drop(ticket);
    }
    assert_eq!(
        small_gate.reliefs(),
        0,
        "sub-threshold admissions must not trigger allocator relief"
    );

    // Cancelled scratch admissions never count toward relief even past 16 MiB.
    let gate = ByteAdmission::new(|| 128 * 1024 * 1024);
    for _ in 0..64 {
        let mut scratch = gate
            .acquire(THREAD_SCRATCH_BYTES, &|| false)
            .expect("admitted");
        scratch.shrink_to(THREAD_SCRATCH_BYTES / 2);
        scratch.cancel_relief();
        drop(scratch);
    }
    assert_eq!(gate.reliefs(), 0);

    // Holding a 16 MiB ticket while a tiny ticket drops must NOT relieve early;
    // relief fires once >= RELIEF_THRESHOLD_BYTES have actually been released.
    let held = gate
        .acquire(RELIEF_THRESHOLD_BYTES, &|| false)
        .expect("admitted");
    let tiny = gate.acquire(1024, &|| false).expect("admitted");
    drop(tiny);
    assert_eq!(
        gate.reliefs(),
        0,
        "still-held bytes have not been freed yet"
    );

    drop(held);
    assert_eq!(
        gate.reliefs(),
        1,
        "draining >= RELIEF_THRESHOLD_BYTES triggers relief once"
    );
}

#[test]
fn with_thread_read_recovers_scratch_on_panic_and_supports_reentrant_fallback() {
    use super::{current_thread_scratch_id, current_thread_scratch_in_use};
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let first_payload = [11_u8; 1024];
    let second_payload = [22_u8; 2048];
    let nested_payload = [33_u8; 512];

    let initial_id = Region::with_thread_read(
        &first_payload[..],
        first_payload.len(),
        &|| Ok(()),
        |buf, eof| {
            assert!(eof);
            assert_eq!(buf, &first_payload[..]);
            assert!(current_thread_scratch_in_use());
            // Re-entrant call while scratch is borrowed falls back cleanly without clobbering outer scratch.
            Region::with_thread_read(
                &nested_payload[..],
                nested_payload.len(),
                &|| Ok(()),
                |inner, inner_eof| {
                    assert!(inner_eof);
                    assert_eq!(inner, &nested_payload[..]);
                    Ok(())
                },
            )?;
            assert!(current_thread_scratch_in_use());
            Ok(current_thread_scratch_id().expect("scratch id"))
        },
    )
    .expect("initial read");
    assert!(!current_thread_scratch_in_use());

    let panicked = catch_unwind(AssertUnwindSafe(|| {
        let _ = Region::with_thread_read(
            &first_payload[..],
            first_payload.len(),
            &|| Ok(()),
            |_buf, _eof| -> std::io::Result<()> {
                assert!(current_thread_scratch_in_use());
                panic!("unwind while THREAD_SCRATCH is borrowed");
            },
        );
    }));
    assert!(panicked.is_err());
    assert!(
        !current_thread_scratch_in_use(),
        "ScratchGuard::drop must clear in_use on unwind"
    );

    let reused_id = Region::with_thread_read(
        &second_payload[..],
        second_payload.len(),
        &|| Ok(()),
        |buf, eof| {
            assert!(eof);
            assert_eq!(buf, &second_payload[..]);
            Ok(current_thread_scratch_id().expect("scratch id"))
        },
    )
    .expect("post-panic read");
    assert_eq!(
        initial_id, reused_id,
        "post-panic read must reuse the exact 512 KiB Region without re-mmapping"
    );
    assert!(super::thread_scratch_allocations() >= 1);
}

#[test]
fn byte_admission_re_evaluates_dynamic_limit_for_queued_waiters() {
    use super::ByteAdmission;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    static DYNAMIC_LIMIT: AtomicUsize = AtomicUsize::new(512);
    static GATE: ByteAdmission = ByteAdmission::new(|| DYNAMIC_LIMIT.load(Ordering::SeqCst));

    DYNAMIC_LIMIT.store(512, Ordering::SeqCst);
    let held = GATE.acquire(512, &|| false).expect("initial ticket");

    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let cancel_waiter = std::sync::Arc::clone(&cancel);
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (done_tx, done_rx) = std::sync::mpsc::channel();

    let waiter = std::thread::spawn(move || {
        let notified = std::cell::Cell::new(false);
        let ticket = GATE.acquire(512, &|| {
            if !notified.replace(true) {
                let _ = entered_tx.send(());
            }
            cancel_waiter.load(Ordering::SeqCst)
        });
        let _ = done_tx.send(ticket.is_some());
    });

    entered_rx
        .recv_timeout(Duration::from_millis(500))
        .expect("waiter entered queue");
    // Raise the dynamic limit while `held` (512 B) is still active so both fit (512 + 512 <= 2048).
    DYNAMIC_LIMIT.store(2048, Ordering::SeqCst);

    let admitted = done_rx.recv_timeout(Duration::from_millis(300));
    if admitted.is_err() {
        cancel.store(true, Ordering::SeqCst);
    }
    waiter.join().expect("waiter joined");
    drop(held);

    assert!(admitted.expect("queued waiter stayed stuck on stale pre-loop limit"));
}

static HOOK_RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn count_hook_run() {
    HOOK_RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The binary's allocator gives back its free pages with every release.
#[test]
fn a_release_runs_the_allocator_hook() {
    super::on_release(count_hook_run);
    let before = HOOK_RUNS.load(std::sync::atomic::Ordering::Relaxed);
    super::release_freed_memory();
    assert!(HOOK_RUNS.load(std::sync::atomic::Ordering::Relaxed) > before);
}

const MB: u64 = 1024 * 1024;

/// The footprint a test's calls read, one per test: tests share the process.
macro_rules! footprint {
    ($name:ident, $read:ident) => {
        static $name: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(100 * MB);
        fn $read() -> Option<u64> {
            Some($name.load(std::sync::atomic::Ordering::Relaxed))
        }
    };
}

fn grow(footprint: &std::sync::atomic::AtomicU64, bytes: u64) {
    footprint.fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
}

fn threshold() -> u64 {
    crate::num::saturating_u64(super::RELIEF_THRESHOLD_BYTES)
}

footprint!(SMALL, small_footprint);

/// A call that grew the process by no more than the relief threshold
/// releases nothing, even as the last one running.
#[test]
fn a_small_call_releases_nothing() {
    let calls = super::Calls::new(small_footprint);
    let call = calls.start();
    grow(&SMALL, threshold());
    assert!(!call.ended());
}

footprint!(HEAVY, heavy_footprint);

/// Calls that grew the process past the threshold release when the last of
/// them ends, never while another runs; the next calls grow from there.
#[test]
fn the_last_of_calls_that_grew_the_process_releases() {
    let calls = super::Calls::new(heavy_footprint);
    let (first, second) = (calls.start(), calls.start());
    grow(&HEAVY, threshold() + 1);
    assert!(!first.ended(), "another call is running");
    assert!(second.ended());
    let third = calls.start();
    grow(&HEAVY, 1);
    assert!(!third.ended(), "grown from the last release's footprint");
}

footprint!(DROPPED, dropped_footprint);

/// A cancelled call (dropped, never ended) still ends: the call after it is
/// the only one running.
#[test]
fn a_dropped_call_ends_without_a_release() {
    let calls = super::Calls::new(dropped_footprint);
    drop(calls.start());
    let call = calls.start();
    grow(&DROPPED, threshold() + 1);
    assert!(call.ended());
}

/// A footprint that cannot be read releases nothing.
#[test]
fn an_unreadable_footprint_releases_nothing() {
    let calls = super::Calls::new(|| None);
    assert!(!calls.start().ended());
}

/// Kept bytes count against the budget as a reservation: memo entries give
/// way, what cannot fit with every memo emptied is refused, and what is given
/// back is free again.
#[test]
fn kept_bytes_count_against_the_budget() {
    static BUDGET: octocode_io::memo::MemoryBudget =
        octocode_io::memo::MemoryBudget::new(|| 10 * 1024 * 1024);
    static KEPT: std::sync::Mutex<Option<octocode_io::memo::Reservation<'static>>> =
        std::sync::Mutex::new(None);
    assert!(super::keep_in(&BUDGET, &KEPT, 4 * 1024 * 1024));
    assert!(super::keep_in(&BUDGET, &KEPT, 4 * 1024 * 1024));
    assert_eq!(BUDGET.reserved(), 8 * 1024 * 1024);
    assert!(
        !super::keep_in(&BUDGET, &KEPT, 4 * 1024 * 1024),
        "past the limit"
    );
    super::unkeep_in(&KEPT, 6 * 1024 * 1024);
    assert_eq!(BUDGET.reserved(), 2 * 1024 * 1024);
    assert!(super::keep_in(&BUDGET, &KEPT, 4 * 1024 * 1024));
}

#[test]
fn a_wait_for_a_second_ticket_on_the_holding_thread_is_seen_as_holding() {
    use super::ByteAdmission;
    static GATE: ByteAdmission = ByteAdmission::new(|| 64);

    let held = GATE.acquire(64, &|| false).expect("first ticket");
    // A second ticket on the same thread can never fit beside the first: the
    // wait sees itself as holding, and stopping it returns no ticket.
    let seen = std::cell::Cell::new(false);
    let second = GATE.acquire(64, &|| {
        seen.set(ByteAdmission::waiting_while_holding());
        true
    });
    assert!(second.is_none());
    assert!(seen.get(), "the wait did not see its own ticket");
    assert!(
        !ByteAdmission::waiting_while_holding(),
        "the mark outlived the wait"
    );
    drop(held);

    // A wait on a thread that holds nothing is not one.
    let other = std::thread::scope(|scope| {
        let blocker = GATE.acquire(64, &|| false).expect("blocker");
        let seen = scope
            .spawn(|| {
                let seen = std::cell::Cell::new(true);
                let ticket = GATE.acquire(64, &|| {
                    seen.set(ByteAdmission::waiting_while_holding());
                    true
                });
                assert!(ticket.is_none());
                seen.get()
            })
            .join()
            .expect("waiter");
        drop(blocker);
        seen
    });
    assert!(
        !other,
        "a wait behind another thread's ticket counted as holding"
    );
}

#[test]
fn oversized_admission_clamps_runs_alone_and_returns_counters_to_zero() {
    use super::{AdmittedLease, ByteAdmission};
    use std::sync::Arc;
    static GATE: ByteAdmission = ByteAdmission::new(|| 100);

    let first = GATE.acquire(250, &|| false).expect("admitted");
    assert_eq!(
        (first.requested_bytes(), first.admitted_bytes()),
        (250, 100)
    );
    let live = GATE.accounting();
    assert_eq!(live.limit_bytes, 100);
    assert_eq!(
        (
            live.in_flight_admitted_bytes,
            live.in_flight_requested_bytes
        ),
        (100, 250)
    );
    assert_eq!(
        (live.oversized_admissions, live.oversized_clamped_bytes),
        (1, 150)
    );

    // A second request waits behind the oversized one: it runs alone, then
    // the next in arrival order.
    let order = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        let waiter = scope.spawn(|| {
            let ticket = GATE.acquire(300, &|| false).expect("admitted");
            order.lock().unwrap().push(ticket.admitted_bytes());
            assert_eq!(GATE.accounting().in_flight_admitted_bytes, 100);
        });
        // The first ticket is the only holder until it drops.
        assert_eq!(GATE.accounting().in_flight_admitted_bytes, 100);
        drop(first);
        waiter.join().unwrap();
    });
    assert_eq!(*order.lock().unwrap(), vec![100]);
    let done = GATE.accounting();
    assert_eq!(
        (
            done.in_flight_admitted_bytes,
            done.in_flight_requested_bytes
        ),
        (0, 0)
    );
    assert_eq!(
        (done.oversized_admissions, done.oversized_clamped_bytes),
        (2, 150 + 200)
    );

    // An in-limit request records nothing oversized; a lease frees on the last owner.
    let lease = Arc::new(AdmittedLease::new(
        GATE.acquire(40, &|| false).expect("admitted"),
        7_u8,
    ));
    assert_eq!(**lease, 7);
    assert_eq!(lease.ticket().requested_bytes(), 40);
    let clone = Arc::clone(&lease);
    drop(lease);
    assert_eq!(GATE.accounting().in_flight_requested_bytes, 40);
    let result = std::thread::spawn(move || {
        let _held = clone;
        panic!("worker failed");
    })
    .join();
    assert!(result.is_err());
    let end = GATE.accounting();
    assert_eq!(
        (end.in_flight_admitted_bytes, end.in_flight_requested_bytes),
        (0, 0)
    );
    assert_eq!(end.oversized_admissions, 2);
}
