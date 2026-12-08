//! DEC Private Mode `2026` synchronized output latch (`150 ms` non-rearming safety ceiling).
//!
//! When a TUI (`claude`, `codex`, `nvim`, `htop`, `lazygit`) brackets a screen redraw in
//! `CSI ? 2026 h` … `CSI ? 2026 l`, [`SyncGate`] suppresses intermediate `Listener` wakeups so
//! half-cleared grids never tear on screen, then wakes `egui` once on `?2026l` (or automatically
//! after `150 ms` via a parked `Condvar` watchdog if a program stalls mid-frame).

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::Waker;

pub(super) const SYNC_TIMEOUT: Duration = Duration::from_millis(150);
const WATCHDOG_IDLE_TTL: Duration = Duration::from_secs(2);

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

    /// Starts a `?2026h` synchronized batch up to `SYNC_TIMEOUT` from now. Repeated `BSU` inside
    /// an active hold does not push the deadline back, preventing runaway starvation.
    pub(super) fn begin(self: &Arc<Self>, wake: &Waker) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.closed {
            return;
        }
        let now = Instant::now();
        if guard.deadline.is_none_or(|d| now >= d) {
            guard.deadline = Some(now + SYNC_TIMEOUT);
        }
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

    /// Whether a `?2026h` hold is currently active and unexpired.
    pub(super) fn is_holding(&self) -> bool {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(deadline) = guard.deadline {
            if Instant::now() < deadline {
                return true;
            }
            guard.deadline = None;
            guard.deferred_wake = false;
        }
        false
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
            if let Some(deadline) = guard.deadline {
                let now = Instant::now();
                if now >= deadline {
                    guard.deadline = None;
                    let should_wake = std::mem::replace(&mut guard.deferred_wake, false);
                    drop(guard);
                    if should_wake {
                        wake();
                    }
                    guard = self
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    continue;
                }
                let wait_for = deadline.saturating_duration_since(now);
                guard = self
                    .cv
                    .wait_timeout(guard, wait_for)
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0;
            } else {
                // Stay parked briefly across consecutive TUI frames so 60fps updates reuse one
                // thread instead of spawning 60 OS threads/sec, then exit cleanly when idle.
                let (next_guard, timed_out) = self
                    .cv
                    .wait_timeout(guard, WATCHDOG_IDLE_TTL)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard = next_guard;
                if timed_out.timed_out() && guard.deadline.is_none() {
                    guard.watchdog_running = false;
                    return;
                }
            }
        }
    }
}
