//! A search's cache outlives it: a later search of the pattern, on any thread,
//! runs with a cache an earlier one made, and the pool keeps a bounded number
//! of them.

use super::super::prescan::prescan_candidates;
use super::super::regex_forms::{CachePool, KeptBytes, cores};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Texts that run every pattern with a sample: two samples of each, in ASCII
/// and after letters outside it, so both forms are searched.
fn texts() -> Vec<String> {
    let mut rng = Lcg(0xcac4e);
    let mut texts = Vec::new();
    for idx in 0..PATTERNS.len() {
        for sample in matching_samples(idx, &mut rng).into_iter().take(2) {
            texts.push(format!("// café Größe\n{sample}"));
            texts.push(sample);
        }
    }
    texts
}

/// One call: a thread of its own scans every text through `pool` in both
/// value forms, and ends.
fn call(pool: &CachePool, texts: &[String]) -> Vec<Vec<SecretSpan>> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                texts
                    .iter()
                    .flat_map(|text| {
                        [ValueForm::Code, ValueForm::Config]
                            .map(|form| spans_by(text, form, &mut pool.hold()))
                    })
                    .collect()
            })
            .join()
            .expect("scanning thread")
    })
}

/// A second call makes no search cache: its new thread searches with the
/// caches the first call's thread made, and finds the same spans.
#[test]
fn a_later_call_on_a_new_thread_makes_no_cache() {
    let pool = CachePool::new();
    let texts = texts();
    let first = call(&pool, &texts);
    let made = pool.made();
    assert!(made > 0, "the first call made no cache");
    let second = call(&pool, &texts);
    assert_eq!(pool.made() - made, 0, "caches the second call made");
    assert_eq!(first, second);
    assert_eq!(
        pool.kept().0,
        made,
        "one search at a time keeps each cache it made"
    );
    assert_eq!(pool.most_kept(), 1);
}

/// Searches of one pattern that run at once each take a cache of their own;
/// when they end the pattern keeps at most one per core and drops the rest.
#[test]
fn a_pattern_keeps_at_most_one_cache_per_core() {
    let pool = CachePool::new();
    let texts = texts();
    let text = texts.first().expect("a sample");
    let mut scans: Vec<_> = (0..cores() + 2).map(|_| pool.hold()).collect();
    for scan in &mut scans {
        // The scan's last search holds its cache until the scan ends.
        assert!(!spans_by(text, ValueForm::Config, scan).is_empty());
    }
    assert!(pool.made() >= cores() + 2);
    drop(scans);
    assert_eq!(pool.most_kept(), cores());
}

/// A text no pattern can match runs no regex, so its scan takes no cache.
#[test]
fn a_scan_that_runs_no_regex_takes_no_cache() {
    let pool = CachePool::new();
    let text = "";
    assert_eq!(prescan_candidates(text).iter().next(), None);
    assert_eq!(
        spans_by(text, ValueForm::Config, &mut pool.hold()),
        Vec::new()
    );
    assert_eq!(pool.kept(), (0, 0));
    assert_eq!(pool.made(), 0);
}

static ADMITTED: AtomicUsize = AtomicUsize::new(0);
static RELEASED: AtomicUsize = AtomicUsize::new(0);

fn counting() -> Option<KeptBytes> {
    Some(KeptBytes {
        admit: |bytes| {
            ADMITTED.fetch_add(bytes, Ordering::Relaxed);
            true
        },
        release: |bytes| {
            RELEASED.fetch_add(bytes, Ordering::Relaxed);
        },
    })
}

/// What the kept caches count against the budget is what they hold: each
/// cache counts its bytes as it is kept and gives them back when dropped.
#[test]
fn kept_caches_count_their_bytes_against_the_budget() {
    let pool = CachePool::charged_to(counting);
    let texts = texts();
    call(&pool, &texts);
    let mut scans: Vec<_> = (0..cores() + 2).map(|_| pool.hold()).collect();
    for scan in &mut scans {
        spans_by(&texts[0], ValueForm::Config, scan);
    }
    // The first scan took the one cache the call kept, and counted: put back
    // last, it finds the pattern full and gives its bytes back.
    while let Some(scan) = scans.pop() {
        drop(scan);
    }
    let counted = ADMITTED.load(Ordering::Relaxed) - RELEASED.load(Ordering::Relaxed);
    assert!(
        RELEASED.load(Ordering::Relaxed) > 0,
        "a cache past the bound gives its bytes back"
    );
    assert_eq!(counted, pool.charged());
    assert_eq!(pool.charged(), pool.kept().1);
}

fn refusing() -> Option<KeptBytes> {
    Some(KeptBytes {
        admit: |_| false,
        release: |_| {},
    })
}

/// A cache the budget refuses is dropped: the pool keeps no byte (a pattern
/// that is one literal searches with an empty cache, which costs nothing kept).
#[test]
fn a_cache_the_budget_refuses_is_dropped() {
    let pool = CachePool::charged_to(refusing);
    let texts = texts();
    call(&pool, &texts);
    assert!(pool.made() > 0);
    assert_eq!(pool.kept().1, 0);
    assert_eq!(pool.charged(), 0);
}
