//! A row's request cap: the provider requests its evaluations may send,
//! counted at each send. A row states its ceiling (every request a refusal
//! or a missing answer can add, `at_most`, plus the transient retries the row
//! shares, `room`) and is held to it, capped or not: a capped row is admitted
//! only when that ceiling fits its `maxRequests`. Only the room past
//! `at_most` is taken by a transient failure's retry, so a retry never takes
//! a request the row's own plan may still need, and nothing is sent once the
//! cap is spent.
use super::ClassificationError;
use octocode_contract_types::ErrorCode;
use std::sync::{Mutex, PoisonError};

/// What a transient failure says when the row's shared retries were spent
/// before its request could be retried as often as the runtime retries one.
pub(crate) const RETRIES_SPENT: &str = "This row's shared transient retries were spent before this request could be retried; its units are left unanswered for a later retry.";

/// A window refusal not retried in the long window: the row's cap has no
/// request left for it.
pub(crate) const LONG_RETRY_UNSENT: &str = "Not retried in the provider's long-context window: this row's request ceiling has no request left for it.";

/// A send the cap has no room for: it is not sent.
pub(crate) fn spent() -> ClassificationError {
    ClassificationError::new(
        ErrorCode::ClassificationOverBudget,
        "This row's request ceiling is spent; the request was not sent.",
        "Retry the unanswered work or narrow the source.",
    )
}

/// What a row may still send.
pub struct RequestCap {
    left: Mutex<Left>,
    settled: tokio::sync::Notify,
    /// The transient retries the row shares: what its stated ceiling counts
    /// past `at_most`.
    room: u64,
    /// A row without `maxRequests`: its ceiling rests on the provider's
    /// stated windows, so a request the provider refuses although its window
    /// holds it still gets its refusal's retry, past the ceiling and counted
    /// ([`Self::past`]); transient retries never pass the room.
    soft: bool,
}

#[derive(Clone, Copy)]
struct Left {
    /// Sends holding retry reservations that may still be returned.
    active: u64,
    /// Requests the row may still send, retries included.
    sends: u64,
    /// Of `sends`, those past the row's ceiling: the room retries take.
    retries: u64,
    /// Requests sent past the ceiling ([`RequestCap::soft`]).
    past: u64,
}

/// What one send took from the cap ([`RequestCap::take`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Grant {
    /// The transient retries the send may take.
    pub(crate) retries: u32,
    /// The send is past the ceiling ([`RequestCap::soft`]).
    past: bool,
}

impl RequestCap {
    /// The cap of a row whose requests are at most `at_most` without
    /// transient retries, and which shares `room` of them: its stated
    /// ceiling, `at_most + room` ([`Self::ceiling`]).
    pub fn held(at_most: u64, room: u64) -> Self {
        Self::new(at_most, room, false)
    }

    /// [`Self::held`] for a row without `maxRequests` ([`Self::soft`]).
    pub fn implicit(at_most: u64, room: u64) -> Self {
        Self::new(at_most, room, true)
    }

    fn new(at_most: u64, room: u64, soft: bool) -> Self {
        let sends = Self::ceiling(at_most, room);
        Self {
            left: Mutex::new(Left {
                active: 0,
                sends,
                retries: sends.saturating_sub(at_most),
                past: 0,
            }),
            settled: tokio::sync::Notify::new(),
            room,
            soft,
        }
    }

    /// Requests sent past the ceiling: refusal retries of requests the
    /// provider's stated windows hold ([`Self::soft`]).
    pub fn past(&self) -> u64 {
        self.with(|left| left.past)
    }

    /// The ceiling a row of `at_most` requests sharing `room` transient
    /// retries states and is held to; a row that sends nothing has nothing
    /// to retry.
    pub fn ceiling(at_most: u64, room: u64) -> u64 {
        if at_most == 0 {
            0
        } else {
            at_most.saturating_add(room)
        }
    }

    /// The transient retries the row shares.
    pub fn room(&self) -> u64 {
        self.room
    }

    fn with<T>(&self, change: impl FnOnce(&mut Left) -> T) -> T {
        change(&mut self.left.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// A reservation is not spent capacity. Wait for in-flight sends to
    /// settle before refusing another send; the caller bounds this wait by
    /// its request deadline and cancellation.
    pub(crate) async fn acquire(&self, retries: u32) -> Option<Grant> {
        loop {
            let settled = self.settled.notified();
            tokio::pin!(settled);
            settled.as_mut().enable();
            if let Some(grant) = self.take(retries) {
                return Some(grant);
            }
            if self.spent() {
                return None;
            }
            settled.await;
        }
    }

    /// Takes one send and up to `retries` retries of it; `None` when the cap
    /// is spent, and the request is not sent. A send reserves only its share
    /// of the retry room left (the room over the planned sends left, rounded
    /// up), so requests in flight at once each keep a retry instead of the
    /// first holding them all. Returns the retries granted.
    pub(crate) fn take(&self, retries: u32) -> Option<Grant> {
        let soft = self.soft;
        self.with(|left| {
            if left.sends == 0 {
                if !soft {
                    return None;
                }
                left.active = left.active.saturating_add(1);
                left.past = left.past.saturating_add(1);
                return Some(Grant {
                    retries: 0,
                    past: true,
                });
            }
            // The planned sends left, this one included; a send past them
            // takes the retry room.
            let planned = left.sends - left.retries.min(left.sends);
            left.sends -= 1;
            if planned == 0 {
                left.retries = left.retries.saturating_sub(1);
            }
            let share = left.retries.div_ceil(planned.max(1));
            let granted = u64::from(retries).min(share).min(left.retries);
            left.retries -= granted;
            left.sends -= granted;
            left.active = left.active.saturating_add(1);
            Some(Grant {
                retries: u32::try_from(granted).unwrap_or(retries),
                past: false,
            })
        })
    }

    /// Returns what a send took and did not use: `attempts` is how many
    /// times it was sent (`0`: never, the gate or the deadline stopped it).
    pub(crate) fn settle(&self, grant: Grant, attempts: u64) {
        let unused_retries = u64::from(grant.retries).saturating_sub(attempts.saturating_sub(1));
        self.with(|left| {
            left.active = left.active.saturating_sub(1);
            if grant.past {
                if attempts == 0 {
                    left.past = left.past.saturating_sub(1);
                }
                return;
            }
            left.retries = left.retries.saturating_add(unused_retries);
            left.sends = left
                .sends
                .saturating_add(unused_retries)
                .saturating_add(u64::from(attempts == 0));
        });
        self.settled.notify_waiters();
    }

    /// Requests the row may still send.
    pub fn left(&self) -> u64 {
        self.with(|left| left.sends)
    }

    /// The row's held request ceiling has no send left: [`Self::take`] refuses the
    /// next one. A row without `maxRequests` ([`Self::soft`]) is never
    /// spent: its refusal retries pass its ceiling, counted.
    pub fn spent(&self) -> bool {
        !self.soft && self.with(|left| left.sends == 0 && left.active == 0)
    }
}

#[cfg(test)]
mod tests;
