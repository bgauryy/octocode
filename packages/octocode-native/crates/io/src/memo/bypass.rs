//! The cache-bypass scope of a call run with `storage.cache = false`: while it
//! is entered, every [`super::Memo::reusable`] memo misses on read and keeps
//! nothing on insert, so the call reuses no result an earlier call computed
//! and leaves none for a later one. Every other memo (continuation pages,
//! what a server published, revocations) ignores it.
//!
//! The state lives only while the code that entered it runs: a scoped future
//! sets it for each poll and restores the thread's state after it, so other
//! tasks polled on the same worker thread never see it.
//!
//! The scope is the running code's: its future's ([`scope_cache_bypass`]),
//! else its thread's ([`with_cache_bypass`], [`enter_cache_bypass`]). Work
//! handed to another thread carries it there with the call's notices
//! ([`crate::notice::carried`]).

use std::cell::Cell;

thread_local! {
    static BYPASSED: Cell<bool> = const { Cell::new(false) };
}

/// Whether the running code is in a cache-bypass scope.
#[must_use]
pub fn is_cache_bypassed() -> bool {
    BYPASSED.with(Cell::get)
}

/// Make `bypass` the current thread's cache-bypass state until the guard
/// drops; it then restores the state the thread had before.
#[must_use = "the bypass scope ends when the guard drops"]
pub fn enter_cache_bypass(bypass: bool) -> EnteredBypass {
    EnteredBypass {
        previous: BYPASSED.with(|cell| cell.replace(bypass)),
        _thread: std::marker::PhantomData,
    }
}

/// Run `work` on this thread with cache bypass `bypass`.
pub fn with_cache_bypass<R>(bypass: bool, work: impl FnOnce() -> R) -> R {
    let _bypass = enter_cache_bypass(bypass);
    work()
}

/// Run `future` with cache bypass `bypass`: the state holds while it is
/// polled, whichever thread polls it, though other calls' futures share
/// that thread.
pub async fn scope_cache_bypass<F: Future>(bypass: bool, future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    std::future::poll_fn(|context| {
        let _bypass = enter_cache_bypass(bypass);
        future.as_mut().poll(context)
    })
    .await
}

/// A thread's cache-bypass state, entered by [`enter_cache_bypass`]; it
/// stays on the thread that entered it.
pub struct EnteredBypass {
    previous: bool,
    _thread: std::marker::PhantomData<*const ()>,
}

impl Drop for EnteredBypass {
    fn drop(&mut self) {
        BYPASSED.with(|cell| cell.set(self.previous));
    }
}

#[cfg(test)]
mod tests;
