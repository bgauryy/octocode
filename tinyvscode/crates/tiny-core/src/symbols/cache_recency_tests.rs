use super::*;
#[test]
fn warm_walk_refreshes_recency_before_capacity_eviction() {
    let base =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-opt/symbols");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let cache = SymbolIndexCache::new();
    let roots: Vec<_> = (0..=MAX_WALK_CACHE_ENTRIES)
        .map(|i| dir.path().join(i.to_string()))
        .collect();
    for root in &roots {
        std::fs::create_dir(root).unwrap();
    }
    for root in &roots[..MAX_WALK_CACHE_ENTRIES] {
        cache.walk_for_root(root, &[]).unwrap();
    }
    cache.walk_for_root(&roots[0], &[]).unwrap();
    cache
        .walk_for_root(&roots[MAX_WALK_CACHE_ENTRIES], &[])
        .unwrap();
    let state = cache.inner.lock().unwrap();
    assert!(state.walks.contains_key(&(roots[0].clone(), vec![])));
    assert!(!state.walks.contains_key(&(roots[1].clone(), vec![])));
    assert_eq!(state.walks.len(), MAX_WALK_CACHE_ENTRIES);
}
