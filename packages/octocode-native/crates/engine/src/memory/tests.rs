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
