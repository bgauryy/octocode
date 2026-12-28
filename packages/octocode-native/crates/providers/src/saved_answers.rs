//! Provider answers kept across requests and processes: what makes a repeat
//! cheap. GitHub and the registries answer through the same store and the same
//! freshness rule ([`octocode_github::SavedAnswer::reuse`]).
//!
//! An answer with nothing any read would redact ([`gate_keeps`]) is kept in the
//! storage mode's store: on disk when persistent, in this runtime when
//! memory-only. Any other answer stays in this process's memory in either mode,
//! so no credential a provider returned reaches a file; every read of it passes
//! the output gate on its way out. A kept answer is keyed by the origin and the
//! exact credential that received it.
//!
//! A stored answer's body lives apart from it, by content: confirming an answer
//! rewrites no body, and a continuation's evidence links the same file
//! ([`octocode_runtime_base::cache::Store::link`]). The credential keys the answer that names a
//! body, so a body is reached only through a credential that received it.
//! Answers that share content share its body, listed by each body's
//! references: a body leaves with the last answer that names it.
//!
//! On disk, a save or forget is applied off the request path: it waits in
//! this process's pending changes ([`Kept::pending`]), which every read here sees
//! first, while one writer on the blocking pool applies them in the order
//! they were made. The writer is tracked with GitHub's rate-limit writes, so
//! a process flushes it before it ends
//! ([`octocode_github::GitHubBudget::flush_detached_writes`]).
use octocode_engine::num::saturating_i64;
use octocode_github::{AnswerBody, ProviderAnswer, SavedAnswer, SavedAnswers};
use octocode_runtime_base::cache::{
    Batch, CacheClass, CacheConfig, CacheKey, CompressedCodec, Directory, DiskCodec, Store,
    TierPolicy,
};
use octocode_runtime_base::security::{ContentSecurity, sanitize_json};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};

/// An answer unused this long is dropped ([`octocode_runtime_base::cache::UNUSED_ANSWER_RETENTION`]).
const UNUSED_RETENTION: CacheClass = octocode_runtime_base::cache::UNUSED_ANSWER_RETENTION;

const NAMESPACE: &str = "provider-answers";
/// Where each credential scope's revocation time is kept.
const EPOCH_NAMESPACE: &str = "provider-answer-epochs";

/// A stored answer: its body is left out and named by digest.
#[derive(Deserialize, Serialize)]
struct Sealed {
    saved: SavedAnswer,
    body: String,
}

/// A body as its raw text.
pub(crate) struct BodyCodec;

impl DiskCodec<AnswerBody> for BodyCodec {
    fn encode(value: &AnswerBody, _limit: u64) -> Option<Vec<u8>> {
        Some(value.as_bytes().to_vec())
    }

    fn decode(bytes: &[u8], _limit: u64) -> Option<AnswerBody> {
        simdutf8::basic::from_utf8(bytes).ok().map(AnswerBody::from)
    }
}

/// How a stored body lies on disk, which a link to it reads back
/// ([`linked_body`]).
type BodyLayout = CompressedCodec<BodyCodec>;

/// The body a link to a stored one holds: the value bytes
/// [`Store::read_link`] returns. `None` when they are no body this store
/// wrote.
pub fn linked_body(bytes: &[u8]) -> Option<AnswerBody> {
    BodyLayout::decode(bytes, Directory::ProviderAnswers.budget().disk_bytes)
}

/// The content address of a body.
pub fn body_digest(body: &AnswerBody) -> String {
    octocode_engine::digest::sha256(body.as_bytes())
}

/// Where a body with this digest is stored.
pub fn body_key(digest: &str) -> CacheKey {
    CacheKey {
        namespace: "provider-answer-bodies".into(),
        scope: String::new(),
        resource: digest.into(),
    }
}

/// Where the answers naming the body with this digest are listed.
fn references_key(digest: &str) -> CacheKey {
    CacheKey {
        namespace: "provider-answer-body-references".into(),
        scope: String::new(),
        resource: digest.into(),
    }
}

/// How a body's references name one answer, without its request text.
fn reference(scope: &str, request: &str) -> String {
    octocode_engine::digest::sha256(format!("{}:{scope}{request}", scope.len()).as_bytes())
}

/// In-process lock stripes ordering per-digest reference updates without
/// serializing concurrent saves of unrelated digests.
const LISTING_STRIPES: usize = 32;
/// How often a caller waiting for its answers' writes asks whether it still
/// may ([`KeptAnswers::settle_requests`]).
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "Cancellation recheck slice: the caller's own deadline ends the wait"
    )
)]
const SETTLE_RECHECK: std::time::Duration = std::time::Duration::from_millis(100);

/// The store behind [`SavedAnswers`].
pub struct KeptAnswers {
    kept: Arc<Kept>,
}

/// The stores of [`KeptAnswers`] and the changes not applied to them yet,
/// shared with the writer that applies them.
struct Kept {
    sealed: Store<Sealed, CompressedCodec>,
    /// Shared by content across requests and credentials.
    bodies: Store<AnswerBody, BodyLayout>,
    /// The answers naming each body, beside it. A body without a list is
    /// named by answers this store cannot tell, so only retention and the
    /// byte budget retire it.
    references: Store<BTreeSet<String>, CompressedCodec>,
    /// Orders this process's reference updates per digest stripe; the entry
    /// lock orders other processes' ([`Store::with_entry_lock`]).
    listing: [Mutex<()>; LISTING_STRIPES],
    held: Store<SavedAnswer>,
    /// When each credential scope was last refused by its origin, in
    /// milliseconds: answers are kept under the scope and that time, so a
    /// revocation leaves the earlier ones unreachable ([`SavedAnswers::revoked`]).
    epochs: Store<u64, CompressedCodec>,
    security: ContentSecurity,
    /// Bodies are read from disk: a probe reads none.
    on_disk: bool,
    /// The memory store's bodies already found to hold their digest, by
    /// digest. That store hands out the one immutable value it keeps, so the
    /// same value is not hashed again; a disk read is a new value, hashed
    /// each time. An entry holds no body: its weak reference keeps the
    /// value's allocation, so no other value can take its address while it
    /// is listed.
    verified: Mutex<Verified>,
    /// Saves and forgets not applied to the disk stores yet.
    pending: Mutex<Pending>,
    /// The most pending changes may hold, in bytes: the budget of the
    /// memory store ([`Self::held`]) the same answers would be held in. A
    /// change past it waits for the writer to apply earlier ones.
    pending_limit: usize,
    /// Signalled each time the writer applies a change or ends.
    applied: Condvar,
    /// Held by a test to keep the writer from applying anything.
    #[cfg(test)]
    writes_held: Mutex<()>,
}

/// One answer's latest change not applied yet: its save, or its forget.
struct Change {
    generation: u64,
    saved: Option<SavedAnswer>,
    bytes: usize,
}

/// What the pending changes say of one answer.
#[expect(
    clippy::large_enum_variant,
    reason = "returned by value to the one read that asked, never stored or collected"
)]
enum Queued {
    /// No change of it waits: the stores answer.
    Nothing,
    /// Its save waits: this answer.
    Saved(SavedAnswer),
    /// Its forget waits: no answer.
    Forgotten,
}

/// [`Kept::pending`]: each answer's latest change, by the scope it is kept
/// under now and its request, and every change in the order it was made.
#[derive(Default)]
struct Pending {
    changes: foldhash::HashMap<(String, String), Change>,
    order: VecDeque<((String, String), u64)>,
    /// Changes issued so far: a change's generation.
    issued: u64,
    /// What the changes hold, in bytes ([`Kept::pending_limit`]).
    bytes: usize,
    /// A writer is queued or running.
    writing: bool,
}

/// The writer's turn: it applies every pending change whether its task runs
/// or a stopping runtime drops it unrun, so no change waits forever.
struct Writer(Arc<Kept>);

impl Drop for Writer {
    fn drop(&mut self) {
        self.0.write_pending();
    }
}

/// What a kept answer holds in memory: its request, headers and body.
fn answer_bytes(saved: &SavedAnswer) -> usize {
    saved.answer.request.len()
        + saved
            .answer
            .headers
            .iter()
            .map(|(name, value)| name.len() + value.len())
            .sum::<usize>()
        + saved.answer.body.len()
}

/// [`Kept`]'s `verified` entries, and how many were alive at the last
/// sweep: one runs when the map doubles past that, so it stays within twice
/// the bodies the store still holds.
#[derive(Default)]
struct Verified {
    bodies: foldhash::HashMap<String, std::sync::Weak<AnswerBody>>,
    alive: usize,
    /// Bodies hashed to check their digest, for tests.
    #[cfg(test)]
    hashed: usize,
}

impl KeptAnswers {
    /// `disk: None` keeps everything in this runtime (`storage.mode` memory).
    pub fn new(disk: Option<PathBuf>) -> Self {
        Self {
            kept: Arc::new(Kept::new(disk)),
        }
    }

    /// Wait until the pending changes to the answers of `requests` are
    /// applied, ahead of every other pending change, or until `waiting` says
    /// to stop: what a caller about to name kept bodies by their files does
    /// first. Other calls' changes are never waited for.
    pub fn settle_requests<'a>(
        &self,
        requests: impl IntoIterator<Item = &'a str>,
        waiting: impl FnMut() -> bool,
    ) {
        self.kept
            .settle_requests(&requests.into_iter().collect(), waiting);
    }
}

impl Kept {
    fn new(disk: Option<PathBuf>) -> Self {
        let retention_floor = UNUSED_RETENTION.ttl();
        let held_budget = CacheConfig::derived();
        let disk_budget = Directory::ProviderAnswers.budget();
        Self {
            on_disk: disk.is_some(),
            sealed: Store::new_with_tier(
                disk_budget.clone(),
                disk.clone(),
                TierPolicy::StampValidated,
            )
            .with_min_ttl(retention_floor),
            bodies: Store::new_with_tier(
                disk_budget.clone(),
                disk.clone(),
                TierPolicy::ContentAddressed,
            )
            .with_min_ttl(retention_floor),
            references: Store::new_with_tier(
                disk_budget.clone(),
                disk.clone(),
                TierPolicy::AuthoritativeDisk,
            )
            .with_min_ttl(retention_floor),
            listing: std::array::from_fn(|_| Mutex::new(())),
            held: Store::new(held_budget.clone(), None),
            epochs: Store::new_with_tier(disk_budget, disk, TierPolicy::StampValidated)
                .with_min_ttl(retention_floor),
            security: ContentSecurity::new(),
            verified: Mutex::default(),
            pending: Mutex::default(),
            pending_limit: usize::try_from(held_budget.disk_bytes).unwrap_or(usize::MAX),
            applied: Condvar::new(),
            #[cfg(test)]
            writes_held: Mutex::new(()),
        }
    }

    fn pending(&self) -> MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the pending changes say of `request` under `scope` (as kept
    /// now).
    fn pending_change(&self, scope: &str, request: &str) -> Queued {
        let pending = self.pending();
        if pending.changes.is_empty() {
            return Queued::Nothing;
        }
        match pending.changes.get(&(scope.to_owned(), request.to_owned())) {
            None => Queued::Nothing,
            Some(Change {
                saved: Some(saved), ..
            }) => Queued::Saved(saved.clone()),
            Some(Change { saved: None, .. }) => Queued::Forgotten,
        }
    }

    /// Queue `saved` (or a forget, `None`) for the writer, which starts if
    /// none is running. With no runtime to write on, it is applied here.
    fn queue(self: &Arc<Self>, scope: String, request: &str, saved: Option<SavedAnswer>) {
        let bytes = scope.len() + request.len() + saved.as_ref().map_or(0, answer_bytes);
        let limit = self.pending_limit;
        let mut pending = self.pending();
        while pending.bytes > 0 && pending.bytes.saturating_add(bytes) > limit {
            pending = self
                .applied
                .wait(pending)
                .unwrap_or_else(PoisonError::into_inner);
        }
        pending.issued += 1;
        let generation = pending.issued;
        let key = (scope, request.to_owned());
        pending.order.push_back((key.clone(), generation));
        if let Some(replaced) = pending.changes.insert(
            key,
            Change {
                generation,
                saved,
                bytes,
            },
        ) {
            pending.bytes -= replaced.bytes;
        }
        pending.bytes += bytes;
        let start = !std::mem::replace(&mut pending.writing, true);
        drop(pending);
        if start {
            let writer = Writer(Arc::clone(self));
            octocode_github::GitHubBudget::detach_write(move || drop(writer));
        }
    }

    /// Apply pending changes in the order they were made until none is
    /// left. A change a later one replaced is applied as that later one.
    fn write_pending(&self) {
        #[cfg(test)]
        let _held = self
            .writes_held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loop {
            let (key, generation, saved) = {
                let mut pending = self.pending();
                let Some((key, generation)) = pending.order.pop_front() else {
                    pending.writing = false;
                    drop(pending);
                    self.applied.notify_all();
                    return;
                };
                match pending.changes.get(&key) {
                    Some(change) if change.generation == generation => {
                        let saved = change.saved.clone();
                        (key, generation, saved)
                    }
                    _ => continue,
                }
            };
            match saved {
                Some(saved) => self.apply_save(&key.0, &key.1, saved),
                None => self.apply_forget(&key.0, &key.1),
            }
            let mut pending = self.pending();
            if pending
                .changes
                .get(&key)
                .is_some_and(|change| change.generation == generation)
                && let Some(applied) = pending.changes.remove(&key)
            {
                pending.bytes -= applied.bytes;
            }
            drop(pending);
            self.applied.notify_all();
        }
    }

    /// [`KeptAnswers::settle_requests`]. A change is applied as its answer's
    /// last one whatever its place, so moving it up reorders nothing a
    /// reader sees.
    fn settle_requests(
        &self,
        requests: &std::collections::HashSet<&str>,
        mut waiting: impl FnMut() -> bool,
    ) {
        let named = |key: &(String, String)| requests.contains(key.1.as_str());
        let mut pending = self.pending();
        let (first, rest): (VecDeque<_>, VecDeque<_>) = std::mem::take(&mut pending.order)
            .into_iter()
            .partition(|(key, _)| named(key));
        pending.order = first;
        pending.order.extend(rest);
        while pending.changes.keys().any(named) && waiting() {
            pending = self
                .applied
                .wait_timeout(pending, SETTLE_RECHECK)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Wait until no change is pending and no writer runs.
    fn settle(&self) {
        let mut pending = self.pending();
        while pending.writing || !pending.order.is_empty() {
            pending = self
                .applied
                .wait(pending)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Whether a change is written off the request path: on disk, with a
    /// runtime to write on.
    fn writes_later(&self) -> bool {
        self.on_disk && tokio::runtime::Handle::try_current().is_ok()
    }

    #[cfg(test)]
    fn clear_disk_l1(&self) {
        self.sealed.clear_memory();
        self.bodies.clear_memory();
        self.references.clear_memory();
        self.epochs.clear_memory();
    }

    /// `scope` as answers are kept under it now: after a revocation, the
    /// scope joined to the time of the last one, so no earlier answer is
    /// named by any request. Retention retires the unreachable ones.
    fn current_scope(&self, scope: &str) -> String {
        let epoch = self
            .epochs
            .get(&CacheKey {
                namespace: EPOCH_NAMESPACE.into(),
                scope: scope.into(),
                resource: String::new(),
            })
            .map_or(0, |epoch| *epoch.value);
        if epoch == 0 {
            scope.to_owned()
        } else {
            format!("{scope}@{epoch}")
        }
    }

    fn key(scope: &str, request: &str) -> CacheKey {
        CacheKey {
            namespace: NAMESPACE.into(),
            scope: scope.into(),
            resource: request.into(),
        }
    }

    /// The body named `digest`, exactly: a file that no longer holds it is
    /// gone. An `Arc<AnswerBody>` allocation already verified in this process
    /// ([`Self::verified`], including `ContentAddressed` L1 hits) is the same
    /// immutable bytes; any newly decoded allocation is hashed.
    fn body(&self, digest: &str) -> Option<AnswerBody> {
        let key = body_key(digest);
        let body = self.bodies.get(&key)?.value;
        let verified = || self.verified.lock().unwrap_or_else(PoisonError::into_inner);
        let known = verified()
            .bodies
            .get(digest)
            .is_some_and(|checked| std::ptr::eq(checked.as_ptr(), Arc::as_ptr(&body)));
        if !known {
            #[cfg(test)]
            {
                verified().hashed += 1;
            }
            if body_digest(&body) != digest {
                verified().bodies.remove(digest);
                self.bodies.remove(&key);
                return None;
            }
            verified().remember(digest, &body);
        }
        Some((*body).clone())
    }

    /// The answer kept for `request`, without reading a sealed answer's body
    /// from disk ([`SavedAnswers::probe`]): a memory store's body is at hand,
    /// so it states the body's length, and an answer whose body is gone is
    /// none.
    fn probed(&self, scope: &str, request: &str) -> Option<(SavedAnswer, Option<usize>)> {
        let scope = &self.current_scope(scope);
        match self.pending_change(scope, request) {
            Queued::Saved(saved) => {
                let length = saved.answer.body.len();
                return Some((saved, Some(length)));
            }
            Queued::Forgotten => return None,
            Queued::Nothing => {}
        }
        let key = Self::key(scope, request);
        if let Some(kept) = self.held.get(&key) {
            let length = kept.value.answer.body.len();
            return Some(((*kept.value).clone(), Some(length)));
        }
        let kept = self.sealed.get(&key)?.value;
        let length = if self.on_disk {
            None
        } else {
            Some(self.bodies.get(&body_key(&kept.body))?.value.len())
        };
        Some((kept.saved.clone(), length))
    }

    /// Run `update` while no other writer changes `digest`'s references.
    fn exclusive<T>(&self, digest: &str, update: impl FnOnce(CacheKey) -> T) -> Option<T> {
        use std::hash::BuildHasher;
        let hash = foldhash::fast::FixedState::default().hash_one(digest);
        let mask = (LISTING_STRIPES - 1) as u64;
        let stripe = usize::try_from(hash & mask).unwrap_or(0);
        let _turn = self.listing[stripe]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let key = references_key(digest);
        self.references
            .with_entry_lock(&key, || update(key.clone()))
    }

    /// Keep `body` under `digest` for the answer `reference`, and that
    /// answer's sealed `record` (its key, value and size) naming it, as one
    /// batch of their store ([`Batch`]): a new body, then the list naming
    /// it, then the record are admitted under one hold of the store's lock
    /// and one reservation, and renamed in that order, so no record names a
    /// body that is not kept. False leaves the answer without them: one could
    /// not be kept.
    fn retain(
        &self,
        digest: &str,
        reference: &str,
        body: AnswerBody,
        (key, sealed, bytes): (CacheKey, Sealed, usize),
    ) -> bool {
        self.exclusive(digest, |listing| {
            let stored = body_key(digest);
            let existed = self.bodies.refresh(&stored);
            let mut batch = Batch::default();
            if !existed {
                let length = body.len();
                self.bodies
                    .stage(&mut batch, stored.clone(), body, length, UNUSED_RETENTION);
            }
            let listed = self.references.get(&listing);
            // A kept body nobody lists is named by answers this store cannot
            // tell: listing only this one would retire theirs with it.
            if !(existed && listed.is_none()) {
                let mut names = listed.map_or_else(BTreeSet::new, |listed| (*listed.value).clone());
                if names.insert(reference.to_owned()) {
                    let bytes = names.iter().map(String::len).sum();
                    self.references
                        .stage(&mut batch, listing, names, bytes, UNUSED_RETENTION);
                } else if !self.references.refresh(&listing) {
                    // Already listed: a confirmation only keeps the list alive.
                    return false;
                }
            }
            self.sealed
                .stage(&mut batch, key, sealed, bytes, UNUSED_RETENTION);
            let kept = batch.publish();
            // A batch cut short after the new body leaves it named by nothing.
            if !kept && !existed {
                self.bodies.remove(&stored);
            }
            kept
        })
        .unwrap_or(false)
    }

    /// The answer `reference` no longer names `digest`'s body, which leaves
    /// with the last answer listed for it.
    fn release(&self, digest: &str, reference: &str) {
        self.exclusive(digest, |key| {
            let Some(listed) = self.references.get(&key) else {
                return;
            };
            let mut names = (*listed.value).clone();
            if !names.remove(reference) {
                return;
            }
            if names.is_empty() {
                self.references.remove(&key);
                self.bodies.remove(&body_key(digest));
                return;
            }
            let bytes = names.iter().map(String::len).sum();
            self.references
                .put_confirmed(key, names, bytes, UNUSED_RETENTION);
        });
    }
}

impl Kept {
    fn load(&self, scope: &str, request: &str) -> Option<SavedAnswer> {
        let scope = &self.current_scope(scope);
        match self.pending_change(scope, request) {
            Queued::Saved(saved) => return Some(saved),
            Queued::Forgotten => return None,
            Queued::Nothing => {}
        }
        let key = Self::key(scope, request);
        if let Some(kept) = self.held.get(&key) {
            return Some((*kept.value).clone());
        }
        let kept = self.sealed.get(&key)?.value;
        let Some(body) = self.body(&kept.body) else {
            self.sealed.remove(&key);
            self.release(&kept.body, &reference(scope, request));
            return None;
        };
        let mut saved = kept.saved.clone();
        saved.answer.body = body;
        Some(saved)
    }

    /// Keep `saved` for `request` under `scope` as kept now.
    fn apply_save(&self, scope: &str, request: &str, mut saved: SavedAnswer) {
        let key = Self::key(scope, request);
        let reference = reference(scope, request);
        let previous = self.sealed.get(&key).map(|kept| kept.value.body.clone());
        let bytes = answer_bytes(&saved) - saved.answer.body.len();
        // The body is hashed once: its digest names it on disk and keys the
        // gate's verdict on it.
        let digest = body_digest(&saved.answer.body);
        // The other store's older answer must not outlive this one.
        if !gate_keeps_digested(&self.security, &saved.answer, &digest) {
            self.sealed.remove(&key);
            if let Some(previous) = previous {
                self.release(&previous, &reference);
            }
            let bytes = bytes + saved.answer.body.len();
            self.held.put_confirmed(key, saved, bytes, UNUSED_RETENTION);
            return;
        }
        self.held.remove(&key);
        let body = std::mem::take(&mut saved.answer.body);
        let record = Sealed {
            saved,
            body: digest.clone(),
        };
        let kept = self.retain(&digest, &reference, body, (key.clone(), record, bytes));
        if !kept {
            // The newer origin answer superseded the older one even when it
            // cannot be kept itself.
            self.sealed.remove(&key);
            self.release(&digest, &reference);
        }
        if let Some(previous) = previous.filter(|previous| *previous != digest) {
            self.release(&previous, &reference);
        }
    }

    fn revoked(&self, scope: &str) {
        let now = u64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |elapsed| elapsed.as_millis()),
        )
        .unwrap_or(1)
        .max(1);
        let key = CacheKey {
            namespace: EPOCH_NAMESPACE.into(),
            scope: scope.into(),
            resource: String::new(),
        };
        // Strictly after the epoch in force, whatever the clock does.
        let at = self
            .epochs
            .get(&key)
            .map_or(now, |epoch| now.max(*epoch.value + 1));
        self.epochs
            .put_confirmed(key, at, size_of::<u64>(), UNUSED_RETENTION);
    }

    /// Drop the answer for `request` under `scope` as kept now.
    fn apply_forget(&self, scope: &str, request: &str) {
        let key = Self::key(scope, request);
        self.held.remove(&key);
        let previous = self.sealed.get(&key).map(|kept| kept.value.body.clone());
        self.sealed.remove(&key);
        if let Some(previous) = previous {
            self.release(&previous, &reference(scope, request));
        }
    }
}

impl SavedAnswers for KeptAnswers {
    fn load(&self, scope: &str, request: &str) -> Option<SavedAnswer> {
        self.kept.load(scope, request)
    }

    fn probe(&self, scope: &str, request: &str) -> Option<(SavedAnswer, Option<usize>)> {
        self.kept.probed(scope, request)
    }

    fn save(&self, scope: &str, request: &str, saved: SavedAnswer) {
        let scope = self.kept.current_scope(scope);
        if self.kept.writes_later() {
            self.kept.queue(scope, request, Some(saved));
        } else {
            // Applied here, after anything still queued.
            self.kept.settle();
            self.kept.apply_save(&scope, request, saved);
        }
    }

    fn revoked(&self, scope: &str) {
        self.kept.revoked(scope);
    }

    fn forget(&self, scope: &str, request: &str) {
        let scope = self.kept.current_scope(scope);
        if self.kept.writes_later() {
            self.kept.queue(scope, request, None);
        } else {
            self.kept.settle();
            self.kept.apply_forget(&scope, request);
        }
    }
}

impl Verified {
    /// List `body` as holding `digest`.
    fn remember(&mut self, digest: &str, body: &Arc<AnswerBody>) {
        self.bodies.insert(digest.to_owned(), Arc::downgrade(body));
        if self.bodies.len() >= self.alive.max(1).saturating_mul(2) {
            self.bodies.retain(|_, checked| checked.strong_count() > 0);
            self.alive = self.bodies.len();
        }
    }
}

/// When the oldest answer of one registry call was reused unasked.
#[derive(Default)]
pub struct ReusedSince(AtomicU64);

impl ReusedSince {
    #[cfg(any(test, feature = "test-support"))]
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    pub fn record(&self, observed_ms: u64) {
        let _ = self
            .0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |known| {
                Some(if known == 0 {
                    observed_ms
                } else {
                    known.min(observed_ms)
                })
            });
    }

    pub fn get(&self) -> Option<u64> {
        Some(self.0.load(Ordering::Relaxed)).filter(|observed| *observed > 0)
    }
}

/// State on a row, as `observedAt` (ISO time), that its evidence includes an
/// answer observed at `observed_ms` that its origin was not asked about again:
/// a saved answer is never presented as current. Per-call metadata beside
/// `rateLimit` and `clientWaits`: whether a run reused, and when, differs
/// between executions of one request, so the pager keeps it out of every
/// snapshot and page measure by its name.
pub fn disclose_reuse(data: &mut Value, observed_ms: u64) {
    let seconds = saturating_i64(observed_ms / 1000);
    if let Some(object) = data.as_object_mut() {
        object.insert(
            "observedAt".into(),
            json!(octocode_runtime_base::civil_date::iso8601_secs(seconds)),
        );
    }
}

/// The gate's verdicts in this process on an answer's request and body, by
/// their digest ([`verdict_key`]). [`body_verdict`] reads nothing else, so a
/// verdict holds for as long as this binary's detector runs. A fresh fetch of
/// the same request that answers the same body (a search asked again, a
/// saved answer GitHub confirmed) differs only in its headers, so it is
/// judged from here; its headers and next link are judged on every call
/// ([`envelope_verdict`]). It never outlives the process: another binary's
/// detector judges an old answer again.
static VERDICTS: LazyLock<Store<bool>> = LazyLock::new(|| Store::new(CacheConfig::derived(), None));

/// Where the verdict on `answer`'s request and body is kept: the digest of
/// exactly those two, the request's length first so no byte crosses the
/// boundary between them.
fn verdict_key(answer: &ProviderAnswer, body_digest: &str) -> CacheKey {
    let mut digest = octocode_engine::digest::HashWriter::default();
    digest.update(format!("{}:", answer.request.len()));
    digest.update(&answer.request);
    digest.update(body_digest);
    CacheKey {
        namespace: "gate-verdicts".into(),
        scope: String::new(),
        resource: hex::encode(digest.finalize()),
    }
}

/// Whether `answer` holds nothing a read of it would redact, so it may be
/// stored: its request and body judged once in this process ([`VERDICTS`],
/// [`body_verdict`]), its headers and next link on each call
/// ([`envelope_verdict`]).
pub fn gate_keeps(security: &ContentSecurity, answer: &ProviderAnswer) -> bool {
    if octocode_io::memo::is_cache_bypassed() {
        return body_verdict(security, answer) && envelope_verdict(security, answer);
    }
    gate_keeps_digested(security, answer, &body_digest(&answer.body))
}

/// [`gate_keeps`] for an answer whose body's digest ([`body_digest`]) is at
/// hand: the body is not hashed again.
fn gate_keeps_digested(security: &ContentSecurity, answer: &ProviderAnswer, digest: &str) -> bool {
    if octocode_io::memo::is_cache_bypassed() {
        return body_verdict(security, answer) && envelope_verdict(security, answer);
    }
    let key = verdict_key(answer, digest);
    let kept = match VERDICTS.get(&key) {
        Some(known) => *known.value,
        None => {
            let verdict = body_verdict(security, answer);
            let bytes = key.resource.len() + size_of::<bool>();
            VERDICTS.put_confirmed(key, verdict, bytes, UNUSED_RETENTION);
            verdict
        }
    };
    kept && envelope_verdict(security, answer)
}

/// The path `answer` is about: the file a blob was read for (its URL names
/// only its SHA), else the location its request asks for.
fn judged_path(answer: &ProviderAnswer) -> String {
    octocode_github::requested_file(&answer.request)
        .map_or_else(|| requested_path(&answer.request), str::to_owned)
}

/// Whether nothing in `answer`'s request or body would be redacted, a JSON
/// body as its values with any base64 file content decoded (GitHub's contents
/// and blob payloads). Each leaf is judged by the path the answer is about,
/// or the nearer path an object of the body names, as a read of that file
/// judges it ([`ContentSecurity::sanitize_stored_leaf`]). A wrong "no" costs
/// a repeat its request, never a credential on disk. A file's raw bytes may
/// parse as JSON, but a read shows them as one text, whose values are judged
/// beside their keys.
fn body_verdict(security: &ContentSecurity, answer: &ProviderAnswer) -> bool {
    let text = answer.body.as_str();
    let mut body =
        serde_json::from_str::<Value>(text).unwrap_or_else(|_| Value::String(text.to_owned()));
    let path = judged_path(answer);
    let file_text = ((octocode_github::requested_file(&answer.request).is_some()
        || path.contains("/contents/"))
        && !body.is_string())
    .then_some(text);
    if holds_credential_file(&answer.request, &body) || !decode_contents(&mut body) {
        return false;
    }
    unchanged(
        security,
        [
            ("path", Value::String(path)),
            ("request", Value::String(answer.request.clone())),
            // Moved, not copied: the body is most of what the gate holds.
            ("body", body),
            (
                "fileText",
                file_text.map_or(Value::Null, |text| Value::String(text.to_owned())),
            ),
        ],
    )
}

/// Whether nothing in `answer`'s headers or next link would be redacted,
/// each judged by the path the answer is about, as its body is.
fn envelope_verdict(security: &ContentSecurity, answer: &ProviderAnswer) -> bool {
    let headers = answer
        .headers
        .iter()
        .map(|(name, value)| {
            Value::Array(vec![
                Value::String(name.clone()),
                Value::String(value.clone()),
            ])
        })
        .collect();
    unchanged(
        security,
        [
            ("path", Value::String(judged_path(answer))),
            ("headers", Value::Array(headers)),
            (
                "next",
                answer.next.clone().map_or(Value::Null, Value::String),
            ),
        ],
    )
}

/// Whether the gate's walk leaves the object of `fields` as it is. The walk
/// reports whether it changed anything, so the value is judged in place: no
/// second copy of it to build and compare.
fn unchanged<const N: usize>(security: &ContentSecurity, fields: [(&str, Value); N]) -> bool {
    let mut exposed = Value::Object(
        fields
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect(),
    );
    let changed = sanitize_json(&mut exposed, &mut |text, path| {
        Ok::<_, std::convert::Infallible>(security.sanitize_stored_leaf(text, path))
    })
    .unwrap_or_else(|never| match never {});
    !changed
}

/// Whether `answer` holds a credential-named file's text, which may hold a
/// secret in no format the gate recognizes: a contents read of that file, or of
/// a symlink to one (its answer names the target), a blob read for it, a
/// code-search page, whose index fragments are text of every file it lists, or
/// a changed-file list (a commit, a comparison, a pull request's files) with a
/// patch of one, by its name or a rename's old name. It stays in this process,
/// as an answer holding a recognized secret does. Every name is judged by the
/// one decision ([`octocode_runtime_base::policy::path::withheld_text_by_default`]).
fn holds_credential_file(request: &str, body: &Value) -> bool {
    let withheld = |path: &str, previous: Option<&str>, target: Option<&str>| {
        octocode_runtime_base::policy::path::withheld_text_by_default(path, previous, target)
    };
    if octocode_github::requested_file(request).is_some_and(|file| withheld(file, None, None)) {
        return true;
    }
    let path = requested_path(request);
    if let Some((_, file)) = path.split_once("/contents/") {
        let target = body["target"]
            .as_str()
            .filter(|_| body["type"] == "symlink");
        return withheld(file, None, target);
    }
    if path.ends_with("/search/code") {
        return body["items"].as_array().is_some_and(|items| {
            items.iter().any(|item| {
                item["path"]
                    .as_str()
                    .is_some_and(|path| withheld(path, None, None))
            })
        });
    }
    body["files"]
        .as_array()
        .or_else(|| body.as_array())
        .is_some_and(|files| {
            files.iter().any(|file| {
                file["patch"].is_string()
                    && file["filename"].as_str().is_some_and(|name| {
                        withheld(name, file["previous_filename"].as_str(), None)
                    })
            })
        })
}

/// The location `METHOD url[?query]…` asks for, with its path's separators as a
/// file's: what a body with no path of its own is about.
fn requested_path(request: &str) -> String {
    let url = request.split_whitespace().nth(1).unwrap_or(request);
    let path = url.split_once('?').map_or(url, |(path, _)| path);
    path.replace("%2F", "/").replace("%2f", "/")
}

/// Replace every base64 `content` with its text; false when one is not
/// UTF-8 text the gate can judge.
fn decode_contents(value: &mut Value) -> bool {
    match value {
        Value::Object(object) => {
            if object.get("encoding").and_then(Value::as_str) == Some("base64")
                && let Some(Value::String(content)) = object.get("content")
            {
                let Some(text) =
                    octocode_github::decode_content(Some("base64"), Some(content.clone()))
                        .ok()
                        .and_then(|bytes| String::from_utf8(bytes).ok())
                else {
                    return false;
                };
                object.insert("content".into(), Value::String(text));
            }
            object.values_mut().all(decode_contents)
        }
        Value::Array(items) => items.iter_mut().all(decode_contents),
        _ => true,
    }
}

#[cfg(test)]
mod tests;
