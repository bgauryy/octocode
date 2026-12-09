//! Progress: steps that update a running notification in place, and the end that turns it
//! into a timed one.

use super::super::notification::{Level, Notification, Progress};
use super::Center;

impl Center {
    /// Updates the progress of the notification with this key, shown, waiting or dismissed (then
    /// only its history entry). Returns whether the key is known.
    pub fn update_progress(&mut self, key: &str, progress: Progress) -> bool {
        let mut known = false;
        if let Some(at) = self.position(key) {
            let notification = &mut self.active[at].notification;
            notification.progress = Some(progress.clone());
            notification.sticky = true;
            known = true;
        }
        if let Some(record) = self.history.iter_mut().find(|r| r.notification.key == key) {
            record.notification.progress = Some(progress);
            record.notification.sticky = true;
            known = true;
        }
        known
    }

    /// Ends the progress of the notification with this key: new level, title and body, no
    /// progress, not sticky, so it expires like any timed one (unless it is an error). It moves to
    /// the top of the history as unread; a dismissed one is not shown again. Returns whether the
    /// key is known.
    pub fn finish(&mut self, key: &str, level: Level, title: &str, body: Option<&str>) -> bool {
        let finished = |notification: &mut Notification| {
            notification.level = level;
            title.clone_into(&mut notification.title);
            notification.body = body.map(str::to_owned);
            notification.progress = None;
            notification.sticky = false;
        };
        let latest = if let Some(at) = self.position(key) {
            let entry = &mut self.active[at];
            finished(&mut entry.notification);
            entry.shown_at = None;
            Some(entry.notification.clone())
        } else {
            self.history
                .iter()
                .find(|r| r.notification.key == key)
                .map(|r| {
                    let mut notification = r.notification.clone();
                    finished(&mut notification);
                    notification
                })
        };
        match latest {
            Some(notification) => {
                self.remember(&notification);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::super::tests_support::{FakeStore, LIMITS, clock, info, keys};
    use super::super::super::{Center, Level, Progress};

    #[test]
    fn update_progress_changes_shown_and_history() {
        let store = FakeStore::default();
        let mut center = Center::new(LIMITS);
        let first = Progress::Fraction {
            done: 0,
            total: 4,
            line: "start".into(),
        };
        center.post(info("job").progress(first), &store);
        center.mark_read();
        let later = Progress::Fraction {
            done: 3,
            total: 4,
            line: "almost".into(),
        };
        assert!(center.update_progress("job", later.clone()));
        assert_eq!(
            center.visible().next().and_then(|n| n.progress.clone()),
            Some(later.clone())
        );
        assert_eq!(
            center
                .history()
                .next()
                .and_then(|r| r.notification.progress.clone()),
            Some(later)
        );
        assert_eq!(center.unread(), 0, "a progress step is not news");
        assert!(!center.update_progress(
            "unknown",
            Progress::Indeterminate {
                line: String::new()
            }
        ));
    }

    #[test]
    fn finish_turns_progress_into_timed() {
        let at = clock();
        let store = FakeStore::default();
        let mut center = Center::new(LIMITS);
        center.post(
            info("install").progress(Progress::Indeterminate {
                line: "downloading".into(),
            }),
            &store,
        );
        center.tick(at(Duration::ZERO));
        center.mark_read();
        let later = LIMITS.expire_after * 10;
        assert!(center.finish("install", Level::Success, "Installed", None));
        let done = center.visible().next().cloned();
        assert!(
            done.as_ref()
                .is_some_and(|n| n.is_timed() && n.progress.is_none())
        );
        assert_eq!(done.map(|n| n.level), Some(Level::Success));
        assert_eq!(center.unread(), 1);

        // The timer starts when it finished, not when it was posted.
        assert_eq!(
            center.tick(at(later)),
            Some(at(later + LIMITS.expire_after))
        );
        center.tick(at(later + LIMITS.expire_after));
        assert_eq!(center.visible().len(), 0);
        assert!(!center.finish("unknown", Level::Info, "x", None));
    }

    #[test]
    fn finishing_with_an_error_stays() {
        let at = clock();
        let store = FakeStore::default();
        let mut center = Center::new(LIMITS);
        center.post(
            info("install").progress(Progress::Indeterminate {
                line: String::new(),
            }),
            &store,
        );
        center.finish("install", Level::Error, "Install failed", Some("exit 1"));
        center.tick(at(Duration::ZERO));
        center.tick(at(LIMITS.expire_after * 100));
        assert_eq!(keys(&center), ["install"]);
    }

    #[test]
    fn waiting_queue_is_bounded_and_preserves_progress() {
        let store = FakeStore::default();
        let mut center = Center::new(LIMITS);
        for i in 0..LIMITS.visible {
            center.post(info(&format!("shown-{i}")).sticky(), &store);
        }
        center.post(
            info("queued-job").progress(Progress::Indeterminate {
                line: "building".into(),
            }),
            &store,
        );
        for i in 0..(LIMITS.history * 3) {
            center.post(info(&format!("flood-{i}")), &store);
        }
        assert!(center.queued() <= LIMITS.history);
        assert!(center.update_progress(
            "queued-job",
            Progress::Fraction {
                done: 1,
                total: 2,
                line: "half".into(),
            }
        ));
    }
}
