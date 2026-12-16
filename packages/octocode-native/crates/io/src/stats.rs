//! What one runtime asked its providers, counted for the CLI's `--stats`.
//!
//! One [`RequestStats`] per provider hangs on the runtime (never a process
//! global, so tests that share a process each read their own). Counting is
//! off the reply path: nothing here reaches a tool answer.
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// Requests a provider sent and answers it reused instead.
#[derive(Debug, Default)]
pub struct RequestStats {
    sent: AtomicU64,
    reused: AtomicU64,
}

/// A reading of [`RequestStats`], the `--stats` line's fields.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StatsSnapshot {
    /// Requests put on the wire, retries and revalidations included.
    pub requests: u64,
    /// Reads answered from a saved answer with nothing sent.
    pub reused: u64,
}

impl RequestStats {
    /// One request is about to go on the wire.
    pub fn count_sent(&self) {
        self.sent.fetch_add(1, Ordering::Relaxed);
    }

    /// One read was answered from a saved answer, nothing sent.
    pub fn count_reused(&self) {
        self.reused.fetch_add(1, Ordering::Relaxed);
    }

    #[must_use]
    pub fn snapshot(&self) -> StatsSnapshot {
        StatsSnapshot {
            requests: self.sent.load(Ordering::Relaxed),
            reused: self.reused.load(Ordering::Relaxed),
        }
    }
}

/// The counters of every provider one runtime asks.
#[derive(Clone, Debug, Default)]
pub struct ProviderStats {
    pub github: Arc<RequestStats>,
    pub packages: Arc<RequestStats>,
    /// Classification provider requests (clasify and ranked reads), and the
    /// evaluations answered from an identical earlier one.
    pub classification: Arc<RequestStats>,
}

#[cfg(test)]
mod tests;
