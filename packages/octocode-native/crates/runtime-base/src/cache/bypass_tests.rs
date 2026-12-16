//! `storage.cache = false`: a cache-bypass scope leaves every store alone, so
//! a cursor's pages are still served in either storage mode.
use super::*;
use octocode_io::memo::with_cache_bypass;

fn key(resource: &str) -> CacheKey {
    CacheKey {
        namespace: "bypass".into(),
        scope: "scope".into(),
        resource: resource.into(),
    }
}

fn put(store: &Store<String>, resource: &str) -> bool {
    store
        .put_confirmed(key(resource), resource.into(), 16, CacheClass::Immutable)
        .1
}

fn served(store: &Store<String>, resource: &str) -> bool {
    store.get(&key(resource)).is_some()
}

#[test]
fn continuation_stores_serve_the_next_page_under_bypass() {
    let home = tempfile::tempdir().expect("home");
    let stores = [
        Store::<String>::new(CacheConfig::derived(), None),
        Store::new(
            CacheConfig::derived(),
            Some(Directory::Continuations.path(home.path())),
        ),
        Store::new(
            CacheConfig::derived(),
            Some(Directory::SectionAssessments.path(home.path())),
        ),
        Store::new_with_tier(
            CacheConfig::derived(),
            Some(Directory::ProviderAnswers.path(home.path())),
            TierPolicy::StampValidated,
        ),
    ];
    for store in &stores {
        with_cache_bypass(true, || {
            assert!(put(store, "page-2"), "the cursor's page is kept");
        });
        with_cache_bypass(true, || {
            assert!(served(store, "page-2"), "a later call reads its page");
            assert!(store.refresh(&key("page-2")));
        });
    }
}
