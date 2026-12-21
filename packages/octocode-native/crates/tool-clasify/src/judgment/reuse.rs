//! Cross-call reuse of finished evaluations, owned by one [`Evaluator`](super::Evaluator).
//!
//! An answer is reused only for the same [`Identity`]: the hash of the exact
//! provider request (evidence, every question, prompt, resolved model, assets)
//! together with the context window, required question count and grouping
//! mode. Only successful billed evaluations enter the cache. Failures and
//! reused answers never replace a fresh result.
//!
//! Each store is bounded by entry count and weight. The oldest answer is
//! dropped first. A reuse is disclosed to the caller ([`Judged::reuse_notice`])
//! and billed nothing: its provider calls are zero.
use super::Judged;
use super::shared::{Identity, Mode};
use octocode_engine::json_size;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// Independent bounds keep a large scan of packed units from expelling
/// ordinary answers. Charge at least the retained heap and the wire size.
const MAX_ENTRIES: usize = 256;
const MAX_BYTES: usize = 4 * 1024 * 1024;

struct Entry {
    value: Arc<Judged>,
    bytes: usize,
    kept_at: Instant,
}

#[derive(Default)]
struct Store {
    entries: HashMap<Identity, Entry>,
    order: VecDeque<Identity>,
    bytes: usize,
}

/// Account for both copies of the key, the entry and its owned payload.
/// No JSON strings are rendered. Reject large trees before walking them
/// again for escaped wire size.
fn weight(judged: &Judged) -> Option<usize> {
    let mut heap = size_of::<(Identity, Identity, Entry, Judged)>()
        + size_of_val(judged.answers.as_slice())
        + size_of_val(judged.request_ids.as_slice())
        + judged.model.len();
    for id in &judged.request_ids {
        heap = heap.saturating_add(id.len());
    }
    let mut wire = judged.model.len();
    for answer in &judged.answers {
        heap = heap.saturating_add(json_size::heap_bytes(answer));
        if heap > MAX_BYTES {
            return None;
        }
        wire = wire.checked_add(json_size::bytes(answer)?)?;
        if wire > MAX_BYTES {
            return None;
        }
    }
    (heap <= MAX_BYTES).then_some(heap.max(wire))
}

#[derive(Default)]
struct Inner {
    singles: Store,
    groups: Store,
}

impl Inner {
    fn store(&mut self, mode: Mode) -> &mut Store {
        match mode {
            Mode::Single => &mut self.singles,
            Mode::Packed => &mut self.groups,
        }
    }
}

#[derive(Default)]
pub struct Reuse {
    inner: Mutex<Inner>,
}

impl super::Evaluator {
    pub fn clear_reused_answers(&self) {
        let old = std::mem::take(&mut *self.reuse.lock());
        drop(old);
    }
}

impl Reuse {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn get(&self, mode: Mode, identity: &Identity) -> Option<(Arc<Judged>, Duration)> {
        let mut inner = self.lock();
        let entry = inner.store(mode).entries.get(identity)?;
        Some((Arc::clone(&entry.value), entry.kept_at.elapsed()))
    }

    pub(super) fn keep(&self, mode: Mode, identity: Identity, value: &Arc<Judged>) {
        if value.provider_calls == 0 || value.reused_after.is_some() {
            return;
        }
        let Some(bytes) = weight(value) else {
            return;
        };
        // Release evicted JSON after unlocking, even if another request
        // has already released the last other reference.
        let mut retired = Vec::new();
        let mut inner = self.lock();
        let store = inner.store(mode);
        if store.entries.contains_key(&identity) {
            return;
        }
        while store.entries.len() >= MAX_ENTRIES || store.bytes + bytes > MAX_BYTES {
            let Some(first) = store.order.pop_front() else {
                break;
            };
            if let Some(dropped) = store.entries.remove(&first) {
                store.bytes -= dropped.bytes;
                retired.push(dropped.value);
            }
        }
        store.bytes += bytes;
        store.order.push_back(identity);
        store.entries.insert(
            identity,
            Entry {
                value: Arc::clone(value),
                bytes,
                kept_at: Instant::now(),
            },
        );
    }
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
/// ago. A single evaluation can cover several questions or need retries.
pub(crate) fn notice(count: u64, oldest_secs: u64) -> Option<String> {
    (count > 0).then(|| {
        let what = octocode_engine::text::counted(count, "evaluation", "evaluations");
        format!(
            "Answers reused for {what} from up to {oldest_secs} s ago (same evidence, questions, prompt and model). No new request or charge for them."
        )
    })
}

impl Judged {
    /// What a reused answer says of itself; `None` for a fresh one.
    pub fn reuse_notice(&self) -> Option<String> {
        notice_of(self.reused_after)
    }
}
