use super::*;

fn backoff(failures: u32) -> StartBackoff {
    StartBackoff {
        failures,
        retry_at: Instant::now(),
        last_error: shared_error("unavailable"),
    }
}

fn cache(capacity: usize) -> BackoffCache {
    BackoffCache::new(NonZeroUsize::new(capacity).expect("non-zero capacity"))
}

#[test]
fn insert_at_capacity_evicts_the_least_recently_used_key() {
    let capacity = 3;
    let mut cache = cache(capacity);
    for index in 0..capacity {
        cache.put(format!("k{index}"), backoff(1));
    }
    assert!(cache.get("k0").is_some(), "a hit refreshes k0");
    cache.put("new".into(), backoff(1));

    assert_eq!(cache.len(), capacity);
    assert!(cache.contains("k0"));
    assert!(!cache.contains("k1"), "the oldest untouched key is evicted");
    assert!(cache.contains("k2"));
    assert!(cache.contains("new"));
}

#[test]
fn replacing_a_key_keeps_the_size_and_refreshes_recency() {
    let mut cache = cache(2);
    cache.put("a".into(), backoff(1));
    cache.put("b".into(), backoff(1));
    cache.put("a".into(), backoff(2));
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.get("a").map(|entry| entry.failures), Some(2));

    cache.put("c".into(), backoff(1));
    assert!(
        !cache.contains("b"),
        "b became the oldest after a was replaced"
    );
    assert!(cache.contains("a"));
}

#[test]
fn pop_and_clear_remove_entries() {
    let mut cache = cache(2);
    cache.put("a".into(), backoff(3));
    cache.put("b".into(), backoff(1));
    assert_eq!(cache.pop("a").map(|entry| entry.failures), Some(3));
    assert!(cache.pop("a").is_none());
    assert!(cache.get("missing").is_none());
    cache.clear();
    assert_eq!(cache.len(), 0);
}
