//! Fixtures shared by the tests: limits, a "Don't ask again" store and a fake clock.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use super::{Center, Level, Limits, NeverStore, Notification, Source};

pub(super) const LIMITS: Limits = Limits {
    visible: 3,
    expire_after: Duration::from_secs(5),
    history: 8,
};

#[derive(Default)]
pub(super) struct FakeStore(pub(super) HashSet<String>);

impl NeverStore for FakeStore {
    fn get(&self, never_key: &str) -> bool {
        self.0.contains(never_key)
    }
    fn set(&mut self, never_key: &str) {
        self.0.insert(never_key.to_owned());
    }
}

pub(super) fn info(key: &str) -> Notification {
    Notification::new(key, format!("title {key}"), Level::Info, Source::App)
}

pub(super) fn keys(center: &Center) -> Vec<&str> {
    center.visible().map(|n| n.key.as_str()).collect()
}

/// A fake clock: an arbitrary start plus offsets; the module never reads the real one.
pub(super) fn clock() -> impl Fn(Duration) -> Instant {
    let start = Instant::now();
    move |after| start + after
}
