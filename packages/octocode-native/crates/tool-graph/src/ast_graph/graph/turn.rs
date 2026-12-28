//! How much of a call's budget a checkpointed build's extraction may use.
//!
//! Extraction commits each file as it goes; linking and publication do not,
//! and a call the runtime cuts at its deadline answers nothing. So a build
//! that can resume ends its extraction at the midpoint of what its call has
//! left, leaving the other half to link and publish, and otherwise answers
//! that the committed extraction resumes on the next call. Every call
//! therefore either publishes or commits more files, and a scope too large
//! for one call finishes over several.
use octocode_runtime_base::execution::cancel::CancellationCheck;
use std::time::Instant;

/// The request's own stop, plus any caller deadline (`cancel.deadline()` or
/// Tokio task-local `CALLER_DEADLINE`) and the end of extraction's share of
/// that budget when resumable.
pub(super) struct ExtractionTurn<'a> {
    cancel: &'a dyn CancellationCheck,
    caller_deadline: Option<Instant>,
    ends: Option<Instant>,
    /// Files the scan's walk found: the turn bounds parsing, never the walk,
    /// so a paused build always knows how many files are left.
    walked: std::sync::atomic::AtomicUsize,
}

fn caller_deadline(cancel: &dyn CancellationCheck) -> Option<Instant> {
    let from_cancel = cancel.deadline();
    let from_task: Option<Instant> = octocode_lsp::caller_wait_deadline().map(Into::into);
    match (from_cancel, from_task) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

impl<'a> ExtractionTurn<'a> {
    /// Half of what `cancel`'s request (or the enclosing caller deadline when
    /// `cancel::halfway` is `None`) has left when extraction can resume
    /// (`resumable`); a build that cannot resume, or a request with no
    /// deadline, extracts until the request itself stops.
    pub(super) fn new(cancel: &'a dyn CancellationCheck, resumable: bool) -> Self {
        let caller = caller_deadline(cancel);
        let ends = if resumable {
            let now = Instant::now();
            caller.map(|deadline| now + deadline.saturating_duration_since(now) / 2)
        } else {
            None
        };
        Self {
            cancel,
            caller_deadline: caller,
            ends,
            walked: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// The request's own stop, which the walk runs under.
    pub(super) fn request(&self) -> &'a dyn CancellationCheck {
        self.cancel
    }

    pub(super) fn record_walk(&self, files: usize) {
        self.walked
            .store(files, std::sync::atomic::Ordering::Relaxed);
    }

    pub(super) fn walked(&self) -> usize {
        self.walked.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Whether extraction's share ended while the request still runs.
    pub(super) fn ended(&self) -> bool {
        self.cancel.check().is_ok() && self.ends.is_some_and(|ends| Instant::now() >= ends)
    }
}

impl CancellationCheck for ExtractionTurn<'_> {
    fn check(&self) -> Result<(), String> {
        self.cancel.check()?;
        let now = Instant::now();
        if self.ends.is_some_and(|ends| now >= ends) {
            return Err("graph extraction used its share of this call's budget".into());
        }
        if self.caller_deadline.is_some_and(|deadline| now >= deadline) {
            return Err("graph extraction reached the caller deadline".into());
        }
        Ok(())
    }

    fn deadline(&self) -> Option<Instant> {
        self.ends.or(self.caller_deadline)
    }

    fn signal(&self) -> Option<&octocode_io::cancellation::Cancellation> {
        self.cancel.signal()
    }
}

#[cfg(test)]
mod tests;
