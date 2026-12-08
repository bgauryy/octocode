//! DEC Private Mode `2026` synchronized output latch (`100 ms` safety ceiling).
//!
//! When a TUI (`claude`, `codex`, `nvim`, `htop`, `lazygit`) brackets a screen redraw in
//! `CSI ? 2026 h` … `CSI ? 2026 l`, [`SyncGate`] suppresses intermediate `Listener` wakeups so
//! half-cleared grids never tear on screen, then wakes `egui` once on `?2026l` (or automatically
//! after `100 ms` via a `Condvar`-cancelable timer if a program stalls mid-frame).

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::Waker;

pub(super) const SYNC_TIMEOUT: Duration = Duration::from_millis(100);

struct State {
    deadline: Option<Instant>,
    deferred_wake: bool,
    watchdog_running: bool,
    closed: bool,
}

pub(super) struct SyncGate {
    state: Mutex<State>,
    cv: Condvar,
}

impl SyncGate {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                deadline: None,
                deferred_wake: false,
                watchdog_running: false,
                closed: false,
            }),
            cv: Condvar::new(),
        })
    }

    /// Starts or extends a `?2026h` synchronized batch up to `SYNC_TIMEOUT` from now.
    pub(super) fn begin(self: &Arc<Self>, wake: &Waker) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.closed {
            return;
        }
        guard.deadline = Some(Instant::now() + SYNC_TIMEOUT);
        if !guard.watchdog_running {
            guard.watchdog_running = true;
            let gate = Arc::clone(self);
            let wake_cb = Arc::clone(wake);
            let _ = std::thread::Builder::new()
                .name("term-sync-2026".into())
                .spawn(move || gate.watchdog_loop(&wake_cb));
        }
        self.cv.notify_all();
    }

    /// Ends a `?2026l` batch and returns `true` if `wake` should fire now.
    pub(super) fn end(&self) -> bool {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let was_active = guard.deadline.take().is_some();
        let deferred = std::mem::replace(&mut guard.deferred_wake, false);
        self.cv.notify_all();
        was_active || deferred
    }

    /// Returns `true` when `Event::Wakeup` should be deferred until `?2026l` or timeout.
    pub(super) fn should_defer_wakeup(&self) -> bool {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(deadline) = guard.deadline {
            if Instant::now() < deadline {
                guard.deferred_wake = true;
                return true;
            }
            guard.deadline = None;
            guard.deferred_wake = false;
        }
        false
    }

    /// Cancels any active `Condvar` wait immediately when `Terminal` drops so zero threads linger.
    pub(super) fn shutdown(&self) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.closed = true;
        guard.deadline = None;
        guard.deferred_wake = false;
        self.cv.notify_all();
    }

    fn watchdog_loop(&self, wake: &Waker) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            if guard.closed {
                guard.watchdog_running = false;
                return;
            }
            let Some(deadline) = guard.deadline else {
                guard.watchdog_running = false;
                return;
            };
            let now = Instant::now();
            if now >= deadline {
                guard.deadline = None;
                let should_wake = std::mem::replace(&mut guard.deferred_wake, false);
                guard.watchdog_running = false;
                drop(guard);
                if should_wake {
                    wake();
                }
                return;
            }
            let wait_for = deadline.saturating_duration_since(now);
            guard = self
                .cv
                .wait_timeout(guard, wait_for)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }
}
