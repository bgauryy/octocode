//! Cross-call reuse of finished evaluations, owned by one [`Evaluator`](super::Evaluator).
//!
//! An answer is reused only for the same [`Identity`]: the hash of the exact
//! provider request (evidence, every question, prompt, resolved model, assets)
//! and the long-context window. A different evidence, model or prompt is a
//! different identity and reaches the provider. Only a successful answer the
//! provider billed is kept, so a reuse never hides a failure and a reused
//! answer is never kept again as a fresh one.
//!
//! The store is bounded in entries and in answer bytes; the oldest answer is
//! dropped first. A reuse is disclosed to the caller ([`Judged::reuse_notice`])
//! and billed nothing: its provider calls are zero.
use super::shared::Identity;
use super::{Judged, QuestionOutcomes};
use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Most answers kept per evaluator.
const MAX_ENTRIES: usize = 256;
/// Most answer bytes (serialized) kept per evaluator.
const MAX_BYTES: usize = 4 * 1024 * 1024;

struct Entry<T> {
    value: T,
    bytes: usize,
    kept_at: Instant,
}

/// A bounded, oldest-first store of finished answers by identity.
struct Store<T> {
    entries: HashMap<Identity, Entry<T>>,
    order: VecDeque<Identity>,
    bytes: usize,
}

impl<T> Default for Store<T> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            bytes: 0,
        }
    }
}

impl<T: Clone> Store<T> {
    fn get(&self, identity: &Identity) -> Option<(T, Duration)> {
        let entry = self.entries.get(identity)?;
        Some((entry.value.clone(), entry.kept_at.elapsed()))
    }

    fn put(&mut self, identity: Identity, value: T, bytes: usize) {
        if bytes > MAX_BYTES || self.entries.contains_key(&identity) {
            return;
        }
        while self.entries.len() >= MAX_ENTRIES || self.bytes + bytes > MAX_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(dropped) = self.entries.remove(&oldest) {
                self.bytes -= dropped.bytes;
            }
        }
        self.bytes += bytes;
        self.order.push_back(identity);
        self.entries.insert(
            identity,
            Entry {
                value,
                bytes,
                kept_at: Instant::now(),
            },
        );
    }
}

fn judged_bytes(judged: &Judged) -> usize {
    judged
        .answers
        .iter()
        .map(|answer| answer.to_string().len())
        .sum::<usize>()
        + judged.model.len()
}

#[derive(Default)]
struct Inner {
    singles: Store<Judged>,
    groups: Store<QuestionOutcomes>,
}

/// The finished evaluations of one evaluator, shared by its clones.
#[derive(Default)]
pub struct Reuse {
    inner: Mutex<Inner>,
}

impl Reuse {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The kept answer for `identity`, unbilled and marked reused.
    pub(super) fn single(&self, identity: &Identity) -> Option<Judged> {
        let (mut judged, age) = self.inner().singles.get(identity)?;
        mark(&mut judged, age);
        Some(judged)
    }

    /// Keep a billed answer; a reused or unbilled one is not kept again.
    pub(super) fn keep_single(&self, identity: Identity, judged: &Judged) {
        if judged.provider_calls == 0 || judged.reused_after.is_some() {
            return;
        }
        self.inner()
            .singles
            .put(identity, judged.clone(), judged_bytes(judged));
    }

    pub(super) fn group(&self, identity: &Identity) -> Option<QuestionOutcomes> {
        let (mut outcomes, age) = self.inner().groups.get(identity)?;
        if let Ok(judged) = &mut outcomes.complete {
            mark(judged, age);
        }
        Some(outcomes)
    }

    /// Keep a packed request's outcomes when every answer was billed and valid.
    pub(super) fn keep_group(&self, identity: Identity, outcomes: &QuestionOutcomes) {
        let Ok(judged) = &outcomes.complete else {
            return;
        };
        if judged.provider_calls == 0
            || judged.reused_after.is_some()
            || outcomes.answers.iter().any(Result::is_err)
        {
            return;
        }
        self.inner()
            .groups
            .put(identity, outcomes.clone(), judged_bytes(judged));
    }
}

/// A reused answer bills nothing: no calls and no tokens, so every sum over
/// askers stays what the provider billed.
fn mark(judged: &mut Judged, age: Duration) {
    judged.provider_calls = 0;
    judged.known_usage_calls = 0;
    judged.input_tokens = 0;
    judged.output_tokens = 0;
    judged.reused_after = Some(age);
}

/// What a row says of the answers it reused: how many, and how long ago the
/// oldest was made; `None` when it reused none.
pub(crate) fn notice_of(ages: impl IntoIterator<Item = Duration>) -> Option<String> {
    let (count, oldest) = ages
        .into_iter()
        .fold((0_u64, Duration::ZERO), |(count, oldest), age| {
            (count + 1, oldest.max(age))
        });
    notice(count, oldest.as_secs())
}

/// The notice for `count` reused evaluations, the oldest made `oldest_secs`
/// ago. One evaluation is one provider request's answers, however many
/// units and questions it answered, so the count is of evaluations.
pub(crate) fn notice(count: u64, oldest_secs: u64) -> Option<String> {
    (count > 0).then(|| {
        let what = octocode_engine::text::counted(count, "evaluation", "evaluations");
        format!(
            "The answers of {what} (one provider request each) were reused from identical evaluations made up to {oldest_secs} s earlier (same evidence, questions, prompt and model): no provider request was made and nothing was billed for them."
        )
    })
}

impl Judged {
    /// What a reused answer says of itself; `None` for a fresh one.
    pub fn reuse_notice(&self) -> Option<String> {
        notice_of(self.reused_after)
    }
}
