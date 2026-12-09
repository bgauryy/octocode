//! Timers: a shown notification that is timed expires a fixed time after it first showed.

use std::time::Instant;

use super::Center;

impl Center {
    /// Starts the timers of newly shown notifications and removes the expired ones. Returns when
    /// the next one expires, so the app can ask to be woken then; `None` when none is timed.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let expire_after = self.limits.expire_after;
        loop {
            let shown = self.active.len().min(self.limits.visible);
            let mut expired = None;
            for (at, entry) in self.active[..shown].iter_mut().enumerate() {
                let shown_at = *entry.shown_at.get_or_insert(now);
                if entry.notification.is_timed() && now.duration_since(shown_at) >= expire_after {
                    expired = Some(at);
                    break;
                }
            }
            // A removal moves a waiting one up, whose timer starts on the next pass.
            match expired {
                Some(at) => {
                    self.active.remove(at);
                }
                None => break,
            }
        }
        self.visible_entries()
            .filter(|e| e.notification.is_timed())
            .filter_map(|e| e.shown_at)
            .map(|shown_at| shown_at + expire_after)
            .min()
    }

    /// Keeps the shown notifications from expiring while the user looks at them (the pointer
    /// is over them): their timers start again at `now`.
    pub fn hold(&mut self, now: Instant) {
        let shown = self.active.len().min(self.limits.visible);
        for entry in &mut self.active[..shown] {
            entry.shown_at = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::super::tests_support::{FakeStore, LIMITS, clock, info, keys};
    use super::super::super::{Center, Level, Notification, Progress, Source};

    #[test]
    fn timed_notification_expires_after_the_duration() {
        let at = clock();
        let store = FakeStore::default();
        let mut center = Center::new(LIMITS);
        center.post(info("a"), &store);

        let deadline = center.tick(at(Duration::ZERO));
        assert_eq!(deadline, Some(at(LIMITS.expire_after)));
        center.tick(at(LIMITS
            .expire_after
            .checked_sub(Duration::from_millis(1))
            .unwrap()));
        assert_eq!(center.visible().len(), 1);
        assert_eq!(center.tick(at(LIMITS.expire_after)), None);
        assert_eq!(center.visible().len(), 0);
    }

    #[test]
    fn a_held_notification_waits_again_from_the_hold() {
        let at = clock();
        let store = FakeStore::default();
        let mut center = Center::new(LIMITS);
        center.post(info("a"), &store);
        center.tick(at(Duration::ZERO));
        let late = LIMITS
            .expire_after
            .checked_sub(Duration::from_millis(1))
            .unwrap();
        center.hold(at(late));
        center.tick(at(LIMITS.expire_after));
        assert_eq!(center.visible().len(), 1, "the hold restarted its timer");
        center.tick(at(late + LIMITS.expire_after));
        assert_eq!(center.visible().len(), 0);
        assert_eq!(center.history().len(), 1, "history keeps expired ones");
    }

    #[test]
    fn a_queued_notification_starts_its_timer_when_shown() {
        let at = clock();
        let store = FakeStore::default();
        let mut center = Center::new(LIMITS);
        for i in 0..=LIMITS.visible {
            center.post(info(&format!("n{i}")), &store);
        }
        let waiting = format!("n{}", LIMITS.visible);
        center.tick(at(Duration::ZERO));
        // The shown ones expire together; the waiting one shows then and lives a full period.
        center.tick(at(LIMITS.expire_after));
        assert_eq!(keys(&center), [waiting.as_str()]);
        center.tick(at((LIMITS.expire_after * 2)
            .checked_sub(Duration::from_millis(1))
            .unwrap()));
        assert_eq!(center.visible().len(), 1);
        center.tick(at(LIMITS.expire_after * 2));
        assert_eq!(center.visible().len(), 0);
    }

    #[test]
    fn replacing_restarts_the_timer() {
        let at = clock();
        let store = FakeStore::default();
        let mut center = Center::new(LIMITS);
        center.post(info("a"), &store);
        center.tick(at(Duration::ZERO));
        let half = LIMITS.expire_after / 2;
        center.post(info("a").body("again"), &store);
        center.tick(at(half));
        center.tick(at(LIMITS.expire_after));
        assert_eq!(center.visible().len(), 1);
        center.tick(at(half + LIMITS.expire_after));
        assert_eq!(center.visible().len(), 0);
    }

    #[test]
    fn errors_sticky_and_progress_stay_until_dismissed() {
        let at = clock();
        let store = FakeStore::default();
        let mut center = Center::new(LIMITS);
        center.post(
            Notification::new("err", "failed", Level::Error, Source::App),
            &store,
        );
        center.post(info("sticky").sticky(), &store);
        let running = Progress::Indeterminate {
            line: "working".into(),
        };
        center.post(info("progress").progress(running), &store);
        assert!(center.visible().all(|n| !n.is_timed()));
        assert!(
            center
                .visible()
                .filter(|n| n.progress.is_some())
                .all(|n| n.sticky)
        );

        assert_eq!(center.tick(at(Duration::ZERO)), None);
        center.tick(at(LIMITS.expire_after * 100));
        assert_eq!(keys(&center), ["err", "sticky", "progress"]);
        assert!(center.dismiss("err"));
        assert_eq!(keys(&center), ["sticky", "progress"]);
    }
}
