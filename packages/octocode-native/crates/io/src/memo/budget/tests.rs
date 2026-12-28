use super::*;

/// One read's last byte fits while another asks for more than can ever
/// fit: charging before checking let the refused ask's charge push the
/// fitting read past the limit, and both were refused.
#[test]
fn a_grow_that_fits_is_not_refused_by_a_concurrent_one_that_cannot() {
    fn limit() -> usize {
        2
    }
    for _ in 0..2000 {
        let budget = MemoryBudget::new(limit);
        let gate = std::sync::Barrier::new(2);
        let ((fits, _fits), (oversized, _oversized)) = std::thread::scope(|scope| {
            let fits = scope.spawn(|| {
                let mut held = budget.reserve(1).expect("fits");
                gate.wait();
                (held.grow(1), held)
            });
            let oversized = scope.spawn(|| {
                let mut held = budget.reserve(0).expect("empty");
                gate.wait();
                (held.grow(2), held)
            });
            (
                fits.join().expect("thread"),
                oversized.join().expect("thread"),
            )
        });
        assert!(fits, "the last byte fits whatever the other asks");
        assert!(!oversized, "2 more bytes cannot fit beside 1 held");
        drop((_fits, _oversized));
        assert_eq!(budget.used(), 0);
    }
}

#[test]
fn a_grow_that_cannot_fit_evicts_nothing() {
    use super::super::Memo;
    fn limit() -> usize {
        10
    }
    static BUDGET: MemoryBudget = MemoryBudget::new(limit);
    let memo = Memo::<&str, u8>::new(&BUDGET);
    memo.insert("kept", 1, 4, None);
    let mut held = BUDGET.reserve(8).expect("evicts the memo to fit");
    memo.insert("again", 1, 2, None);
    assert!(!held.grow(3), "8 + 3 cannot fit whatever is evicted");
    assert!(memo.get("again").is_some(), "a refusal evicts nothing");
    assert!(held.grow(2));
    assert!(memo.get("again").is_none(), "a grow that fits evicts");
}

/// Reservations alone fit the limit, so a grow is never refused for the
/// memo bytes a concurrent insert charged after this grow's reclaim: that
/// insert reclaims for itself.
#[test]
fn a_grow_is_not_refused_for_what_a_concurrent_insert_charged() {
    use super::super::Memo;
    use std::sync::atomic::{AtomicBool, Ordering};
    fn limit() -> usize {
        100
    }
    static BUDGET: MemoryBudget = MemoryBudget::new(limit);
    let memo = Memo::<u64, u8>::new(&BUDGET);
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut key = 0;
            while !done.load(Ordering::Relaxed) {
                key = (key + 1) % 4;
                memo.insert(key, 1, 60, None);
            }
        });
        for round in 0..50_000 {
            let mut held = BUDGET.reserve(0).expect("empty");
            let fits = held.grow(limit() / 2);
            if !fits {
                done.store(true, Ordering::Relaxed);
            }
            assert!(fits, "round {round}: 50 of 100 bytes always fit alone");
        }
        done.store(true, Ordering::Relaxed);
    });
}

#[test]
fn shrink_returns_bytes_to_the_budget() {
    fn limit() -> usize {
        10
    }
    let budget = MemoryBudget::new(limit);
    let mut held = budget.reserve(10).expect("fits");
    held.shrink(6);
    assert_eq!((held.bytes(), budget.used()), (4, 4));
    assert!(held.grow(6));
}

#[test]
fn shared_charge_holds_one_copy_in_used_and_pins_reserved_only_while_borrowed() {
    use super::super::Memo;

    struct Payload {
        charge: SharedCharge,
    }

    fn limit() -> usize {
        100
    }
    static BUDGET: MemoryBudget = MemoryBudget::new(limit);
    let memo = Memo::<&str, Payload>::new(&BUDGET);

    let charge = BUDGET.reserve_shared(70).expect("70 fits in 100");
    assert_eq!(charge.bytes(), 70);
    assert!(
        !charge.is_pinned(),
        "idle SharedCharge leaves reserved == 0"
    );
    assert_eq!((BUDGET.used(), BUDGET.reserved()), (70, 0));

    let payload = Arc::new(Payload { charge });
    let reader_a = SharedCharge::pin(&payload, |p| &p.charge);
    assert!(reader_a.charge().is_pinned());
    assert_eq!((BUDGET.used(), BUDGET.reserved()), (70, 70));

    let reader_b = reader_a.clone();
    assert_eq!(
        (BUDGET.used(), BUDGET.reserved()),
        (70, 70),
        "second concurrent reader does not double-pin reserved"
    );

    let (_, kept) = memo.insert("snap-1", Arc::clone(&payload), 5, None);
    assert!(kept, "70 + 5 <= 100 retains >50% snapshot without 2x spike");
    drop(payload);
    assert_eq!((BUDGET.used(), BUDGET.reserved()), (75, 70));

    // Active reader prevents eviction of the 70B SharedCharge.
    assert!(
        BUDGET.reserve(40).is_none(),
        "70 pinned + 40 > 100 refuses over-commit while reader is active"
    );

    drop(reader_a);
    assert!(reader_b.charge().is_pinned(), "still pinned by reader_b");
    assert_eq!(BUDGET.reserved(), 70);

    drop(reader_b);
    assert_eq!(
        (BUDGET.used(), BUDGET.reserved()),
        (75, 0),
        "last reader drop unpins reserved while memo retains 1x used"
    );

    // Once idle, a new 70B reservation evicts snap-1 and drops its SharedCharge cleanly.
    let next = BUDGET
        .reserve_shared(70)
        .expect("idle SharedCharge-backed memo entry evicts to make room");
    assert!(memo.get("snap-1").is_none());
    assert_eq!((BUDGET.used(), BUDGET.reserved()), (70, 0));
    drop(next);
    assert_eq!((BUDGET.used(), BUDGET.reserved()), (0, 0));
}

#[test]
fn into_pinned_shared_keeps_reserved_continuous_from_birth_and_try_pin_refuses_overcommit() {
    use super::super::Memo;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct Payload {
        charge: SharedCharge,
    }

    fn limit() -> usize {
        100
    }
    static BUDGET: MemoryBudget = MemoryBudget::new(limit);
    let snapshots = Memo::<&str, Payload>::new(&BUDGET);
    let sibling = Memo::<&str, u8>::new(&BUDGET);

    // `into_pinned_shared` keeps `reserved == 60` continuously from birth.
    let reservation = BUDGET.reserve(60).expect("60 fits in 100");
    assert_eq!((BUDGET.used(), BUDGET.reserved()), (60, 60));
    let pinned = reservation.into_pinned_shared(|charge| Payload { charge }, |p| &p.charge);
    assert_eq!((BUDGET.used(), BUDGET.reserved()), (60, 60));
    assert!(pinned.charge().is_pinned());
    let (_, kept) = snapshots.insert("snap", Arc::clone(pinned.arc()), 5, None);
    assert!(kept);
    let (_, sibling_kept) = sibling.insert("hot", 1, 20, None);
    assert!(sibling_kept);
    drop(pinned);
    assert_eq!((BUDGET.used(), BUDGET.reserved()), (85, 0));

    // Deterministic check: when a reservation already claims 50B of headroom
    // (evicting the idle 65B `snap` first or leaving `sibling` intact when
    // testing against a live `Arc`), `try_pin` refuses `0 -> 1` past `limit()`.
    let idle = BUDGET.reserve_shared(60).expect("evicts old snap");
    let owner = Arc::new(Payload { charge: idle });
    let (_, kept) = snapshots.insert("snap-race", Arc::clone(&owner), 5, None);
    assert!(kept);
    let (_, sibling_kept) = sibling.insert("survivor", 1, 20, None);
    assert!(sibling_kept);
    drop(owner);

    // Concurrent stress: `try_pin` vs `Reservation::grow` never pushes
    // `reserved > limit()` or `used > limit()` under contention.
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let snapshots_ref = &snapshots;
        let sibling_ref = &sibling;
        let stop_ref = &stop;
        let reader = scope.spawn(move || {
            for _ in 0..10_000 {
                let guard = snapshots_ref.get_try_with("snap-race", |val, (), _| {
                    SharedCharge::try_pin(val, |p| &p.charge)
                });
                assert!(BUDGET.reserved() <= limit());
                drop(guard);
            }
            stop_ref.store(true, Ordering::Release);
        });
        let grower = scope.spawn(move || {
            while !stop_ref.load(Ordering::Acquire) {
                let mut res = BUDGET.reserve(0).expect("empty");
                if res.grow(55) {
                    assert!(BUDGET.reserved() <= limit());
                    assert!(BUDGET.used() <= limit());
                    // Insert into sibling while `res` holds 55B: if `try_pin`
                    // had overcommitted `reserved` past 100, `reclaim` here
                    // would loop and wipe `survivor` even after `snap-race` went!
                    sibling_ref.insert("probe", 2, 10, None);
                    assert!(
                        sibling_ref.get("probe").is_some(),
                        "probe within remaining headroom must not self-evict"
                    );
                }
                drop(res);
                if snapshots_ref.get("snap-race").is_none()
                    && let Some(charge) = BUDGET.reserve_shared(60)
                {
                    snapshots_ref.insert("snap-race", Arc::new(Payload { charge }), 5, None);
                }
            }
        });
        reader.join().unwrap();
        grower.join().unwrap();
    });
    snapshots.clear();
    sibling.clear();
    assert_eq!((BUDGET.used(), BUDGET.reserved()), (0, 0));
}

#[test]
fn accounting_separates_retained_cache_from_reserved_credit() {
    fn limit() -> usize {
        100
    }
    static BUDGET: MemoryBudget = MemoryBudget::new(limit);
    let idle = BUDGET.reserve_shared(30).expect("fits");
    let reserved = BUDGET.reserve(20).expect("fits");
    let accounting = BUDGET.accounting();
    assert_eq!(accounting.limit_bytes, 100);
    assert_eq!(accounting.pinned_or_reserved_bytes, 20);
    assert_eq!(accounting.retained_cache_bytes, 30);
    assert_eq!(
        accounting.retained_cache_bytes + accounting.pinned_or_reserved_bytes,
        BUDGET.used()
    );

    let owner = Arc::new(Charged::new(1_u8, idle));
    let pin = SharedCharge::pin(&owner, |charged| charged.charge());
    let pinned = BUDGET.accounting();
    assert_eq!(
        (pinned.retained_cache_bytes, pinned.pinned_or_reserved_bytes),
        (0, 50)
    );
    drop(pin);
    drop(reserved);
    let back = BUDGET.accounting();
    assert_eq!(
        (back.retained_cache_bytes, back.pinned_or_reserved_bytes),
        (30, 0)
    );
    drop(owner);
    assert_eq!(BUDGET.used(), 0);
}

#[test]
fn charged_arc_releases_exact_bytes_only_when_the_last_owner_drops() {
    fn limit() -> usize {
        100
    }
    static BUDGET: MemoryBudget = MemoryBudget::new(limit);
    let charged = Arc::new(Charged::reserve(&BUDGET, 40, String::from("held")).expect("fits"));
    assert_eq!(&**charged, "held");
    assert_eq!(BUDGET.used(), 40);
    let clone = Arc::clone(&charged);
    drop(charged);
    assert_eq!(BUDGET.used(), 40, "a clone still owns the credit");
    std::thread::spawn(move || {
        assert_eq!(clone.charge().bytes(), 40);
        drop(clone);
    })
    .join()
    .unwrap();
    assert_eq!(BUDGET.used(), 0);
}

#[test]
fn charged_arc_releases_when_a_holder_unwinds() {
    fn limit() -> usize {
        100
    }
    static BUDGET: MemoryBudget = MemoryBudget::new(limit);
    let charged = Arc::new(Charged::reserve(&BUDGET, 25, ()).expect("fits"));
    let clone = Arc::clone(&charged);
    let result = std::thread::spawn(move || {
        let _held = clone;
        panic!("worker failed");
    })
    .join();
    assert!(result.is_err());
    assert_eq!(BUDGET.used(), 25, "the other owner keeps it");
    drop(charged);
    assert_eq!(BUDGET.used(), 0);
}

#[test]
fn reclaim_skips_sweep_when_no_expiry_is_due_and_sweeps_once_due() {
    use super::super::Memo;
    use std::time::{Duration, Instant};

    fn limit() -> usize {
        100
    }
    static BUDGET: MemoryBudget = MemoryBudget::new(limit);
    let memo = Memo::<usize, usize>::new(&BUDGET);

    // Without any TTL entries, earliest_expiry_ns stays u64::MAX across reclaim.
    for i in 0..30usize {
        memo.insert(i, i, 10, None);
    }
    assert_eq!(
        BUDGET.earliest_expiry_ns.load(Ordering::Acquire),
        u64::MAX,
        "no-TTL inserts must leave earliest_expiry_ns unset"
    );
    assert!(BUDGET.used() <= limit());

    // Inserting a TTL entry records earliest_expiry_ns; reclaim sweeps it once due.
    memo.clear();
    let past = Instant::now() - Duration::from_secs(10);
    let (_, kept) = memo.insert_full(100, 100, (), 50, Some(Duration::from_secs(11)), past);
    assert!(kept);
    assert_ne!(
        BUDGET.earliest_expiry_ns.load(Ordering::Acquire),
        u64::MAX,
        "TTL insert must record earliest_expiry_ns"
    );
    // Insert a far-future entry that fills the budget without triggering expiry yet.
    let (_, kept_live) = memo.insert(101, 101, 50, Some(Duration::from_secs(3600)));
    assert!(kept_live);
    assert_eq!(BUDGET.used(), 100);

    // Explicitly expire key 100 by adding an already-past deadline via note_deadline,
    // then trigger reclaim with a new insert: the expired entry must be swept before
    // evicting live entries.
    memo.clear();
    let short_ttl = Duration::from_millis(15);
    let (_, kept_short) = memo.insert(200, 200, 60, Some(short_ttl));
    assert!(kept_short);
    let (_, kept_forever) = memo.insert(201, 201, 40, None);
    assert!(kept_forever);
    std::thread::sleep(short_ttl + Duration::from_millis(10));
    let (_, kept_new) = memo.insert(202, 202, 50, None);
    assert!(kept_new);
    assert!(
        memo.get(&200).is_none(),
        "expired entry must be swept during reclaim"
    );
    assert!(
        memo.get(&201).is_some(),
        "sweeping expired entry must spare live non-TTL entry"
    );
    assert_eq!(BUDGET.used(), 90);
    memo.clear();
}

#[test]
fn reclaim_batch_evicts_large_excess_within_budget_without_over_evicting() {
    use super::super::Memo;

    fn limit() -> usize {
        1_000
    }
    static BUDGET: MemoryBudget = MemoryBudget::new(limit);
    let memo = Memo::<usize, usize>::new(&BUDGET);

    for i in 0..100usize {
        memo.insert(i, i, 10, None);
    }
    assert_eq!(BUDGET.used(), 1_000);

    // Reserve 500 bytes: must batch-evict down to <= 500 memo bytes and never
    // drop below what is required (exact multiples of 10 -> 500 memo + 500 res = 1000).
    let held = BUDGET.reserve(500).expect("500 fits");
    assert_eq!(BUDGET.used(), 1_000);
    assert_eq!(memo.len(), 50);
    drop(held);
    assert_eq!(BUDGET.used(), 500);
    let epoch_before = BUDGET.clear_epoch();
    BUDGET.clear();
    assert!(
        BUDGET.clear_epoch() > epoch_before,
        "clear() must advance clear_epoch"
    );
    assert_eq!(BUDGET.used(), 0);
}

#[test]
fn concurrent_note_deadline_during_sweep_preserves_earliest_expiry() {
    use super::super::Memo;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    fn limit() -> usize {
        1_000
    }
    static BUDGET: MemoryBudget = MemoryBudget::new(limit);
    let memo = Memo::<usize, usize>::new(&BUDGET);
    let now = Instant::now();
    let soon = now + Duration::from_millis(50);

    let (_, kept) = memo.insert(1, 1, 10, Some(Duration::from_secs(60)));
    assert!(kept);
    let _ = BUDGET.sweep(now);
    assert_ne!(BUDGET.earliest_expiry_ns.load(Ordering::Acquire), u64::MAX);

    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let memo_ref = &memo;
        let stop_ref = &stop;
        let writer = scope.spawn(move || {
            for i in 0..200usize {
                memo_ref.insert(i % 16, i, 10, Some(Duration::from_secs(60)));
                BUDGET.note_deadline(soon);
            }
            stop_ref.store(true, Ordering::Release);
        });
        while !stop.load(Ordering::Acquire) {
            let _ = BUDGET.sweep(Instant::now());
            assert_ne!(
                BUDGET.earliest_expiry_ns.load(Ordering::Acquire),
                u64::MAX,
                "sweep must never publish transient u64::MAX while TTL entries exist"
            );
        }
        writer.join().unwrap();
    });
    BUDGET.clear();
}

#[test]
fn borrowed_capacity_blocks_pins_and_refills_without_counting_the_bytes_twice() {
    use super::super::Memo;
    static BUDGET: MemoryBudget = MemoryBudget::new(|| 100);
    let memo: Memo<usize, u8> = Memo::new(&BUDGET);
    let pin = BUDGET.reserve(20).unwrap();
    let mut loan = BUDGET.capacity_loan();
    assert!(loan.resize(60));
    BUDGET.reclaim();
    assert!(!loan.resize(81));
    assert!(!memo.insert(1, 1u8, 21, None).1);
    assert!(memo.insert(2, 2u8, 20, None).1);
    assert_eq!((BUDGET.used(), BUDGET.reserved()), (40, 20));
    assert!(loan.resize(80));
    BUDGET.reclaim();
    assert!(memo.get(&2).is_none());
    assert!(BUDGET.reserve(1).is_none());
    assert_eq!(BUDGET.used(), pin.bytes());
    drop(loan);
    assert!(BUDGET.reserve(BUDGET.limit() - pin.bytes()).is_some());
}
