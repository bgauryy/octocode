//! The center: the notifications shown, waiting and past, and the rules between them.

mod expiry;
mod progress;

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::notification::{NEVER_BUTTON, Notification, Source};

/// Where "Don't ask again" is remembered. The app implements it with its state store.
pub trait NeverStore {
    /// Whether the user asked not to see notifications with this never key.
    fn get(&self, never_key: &str) -> bool;
    /// Records that the user asked not to see them again.
    fn set(&mut self, never_key: &str);
}

/// A button the user clicked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clicked {
    pub key: String,
    /// The button's id; [`NEVER_BUTTON`] for "Don't ask again".
    pub button: String,
    pub source: Source,
}

/// The sizes and times the app chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The most toasts shown at once.
    pub visible: usize,
    /// How long a timed notification shows.
    pub expire_after: Duration,
    /// The most notifications kept in the history.
    pub history: usize,
}

/// A notification in the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub notification: Notification,
    pub read: bool,
}

#[derive(Debug)]
struct Entry {
    notification: Notification,
    /// When it first showed with its current content; `None` until the next tick.
    shown_at: Option<Instant>,
}

/// The notifications shown, waiting and past, and the rules between them.
#[derive(Debug)]
pub struct Center {
    limits: Limits,
    /// Shown ones first (up to `limits.visible`), then the waiting ones, in posting order.
    active: Vec<Entry>,
    /// Newest first.
    history: VecDeque<Record>,
    unread: usize,
    /// Actionable notifications (with buttons) evicted from the waiting queue before showing.
    evicted: Vec<(String, Source)>,
}

impl Center {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            active: Vec::new(),
            history: VecDeque::new(),
            unread: 0,
            evicted: Vec::new(),
        }
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Changes the limits, e.g. when the text size changes. A smaller history drops the oldest.
    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
        self.trim_active();
        self.trim_history();
    }

    /// Shows a notification, or replaces the one with its key in place. Returns `false`, and does
    /// nothing, when its never key was turned off in `store`.
    pub fn post(&mut self, mut notification: Notification, store: &dyn NeverStore) -> bool {
        if let Some(never_key) = &notification.never_key
            && store.get(never_key)
        {
            return false;
        }
        notification.normalize();
        self.remember(&notification);
        if let Some(at) = self.position(&notification.key) {
            self.active[at] = Entry {
                notification,
                shown_at: None,
            };
        } else {
            self.active.push(Entry {
                notification,
                shown_at: None,
            });
            self.trim_active();
        }
        true
    }

    /// Keeps a notification in the history only: no toast, unread so the bell counts it. For
    /// what the user did not ask for at that moment, such as a background service that could not
    /// start. Its never key is honored like [`Center::post`]'s; returns `false` when it is off.
    pub fn record(&mut self, mut notification: Notification, store: &dyn NeverStore) -> bool {
        if let Some(never_key) = &notification.never_key
            && store.get(never_key)
        {
            return false;
        }
        notification.normalize();
        self.remember(&notification);
        true
    }

    /// Removes the notification with this key from the screen and the queue; the history keeps it.
    /// Returns whether it was there.
    pub fn dismiss(&mut self, key: &str) -> bool {
        match self.position(key) {
            Some(at) => {
                self.active.remove(at);
                true
            }
            None => false,
        }
    }

    /// The user clicked a button of a shown or waiting notification. The notification is
    /// dismissed; "Don't ask again" also records its never key in `store`. `None` when the key or
    /// the button is not there.
    pub fn click(
        &mut self,
        key: &str,
        button: &str,
        store: &mut dyn NeverStore,
    ) -> Option<Clicked> {
        let at = self.position(key)?;
        let notification = &self.active[at].notification;
        if !notification.buttons.iter().any(|b| b.id == button) {
            return None;
        }
        if button == NEVER_BUTTON
            && let Some(never_key) = &notification.never_key
        {
            store.set(never_key);
        }
        let entry = self.active.remove(at);
        Some(Clicked {
            key: entry.notification.key,
            button: button.to_owned(),
            source: entry.notification.source,
        })
    }

    /// The notifications shown now, oldest first.
    pub fn visible(&self) -> impl ExactSizeIterator<Item = &Notification> + DoubleEndedIterator {
        self.visible_entries().map(|e| &e.notification)
    }

    /// How many wait for room on the screen.
    pub fn queued(&self) -> usize {
        self.active.len().saturating_sub(self.limits.visible)
    }

    /// Every notification posted, the latest content per key, newest first.
    pub fn history(&self) -> impl ExactSizeIterator<Item = &Record> + DoubleEndedIterator {
        self.history.iter()
    }

    /// How many history entries are unread.
    pub fn unread(&self) -> usize {
        self.unread
    }

    /// Marks the whole history read, e.g. when the history opens.
    pub fn mark_read(&mut self) {
        for record in &mut self.history {
            record.read = true;
        }
        self.unread = 0;
    }

    /// Clears past notifications from the history and resets the unread count.
    /// Active toasts remain visible until dismissed or expired.
    pub fn clear_history(&mut self) {
        self.history.clear();
        self.unread = 0;
    }

    fn visible_entries(&self) -> impl ExactSizeIterator<Item = &Entry> + DoubleEndedIterator {
        self.active[..self.active.len().min(self.limits.visible)].iter()
    }

    fn position(&self, key: &str) -> Option<usize> {
        self.active.iter().position(|e| e.notification.key == key)
    }

    /// Puts the latest content of a notification at the top of the history, unread.
    fn remember(&mut self, notification: &Notification) {
        if let Some(at) = self
            .history
            .iter()
            .position(|r| r.notification.key == notification.key)
            && let Some(old) = self.history.remove(at)
            && !old.read
        {
            self.unread -= 1;
        }
        self.history.push_front(Record {
            notification: notification.clone(),
            read: false,
        });
        self.unread += 1;
        self.trim_history();
    }

    /// Drains `(key, source)` pairs of actionable notifications evicted from the waiting queue
    /// before the user could answer them so callers never hang awaiting a lost prompt.
    pub fn take_evicted(&mut self) -> Vec<(String, Source)> {
        std::mem::take(&mut self.evicted)
    }

    fn trim_active(&mut self) {
        const MAX_EVICTED_BACKLOG: usize = 256;
        let cap = self.limits.visible.saturating_add(self.limits.history);
        while self.active.len() > cap && self.active.len() > self.limits.visible {
            let victim = self.active[self.limits.visible..]
                .iter()
                .position(|entry| entry.notification.progress.is_none())
                .map_or(self.limits.visible, |offset| self.limits.visible + offset);
            let removed = self.active.remove(victim);
            if !removed.notification.buttons.is_empty() {
                if self.evicted.len() >= MAX_EVICTED_BACKLOG {
                    self.evicted.remove(0);
                }
                self.evicted
                    .push((removed.notification.key, removed.notification.source));
            }
        }
    }

    fn trim_history(&mut self) {
        while self.history.len() > self.limits.history {
            if let Some(old) = self.history.pop_back()
                && !old.read
            {
                self.unread -= 1;
            }
        }
    }
}

#[cfg(test)]
mod tests;
