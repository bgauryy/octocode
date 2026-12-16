//! What each model's context windows have taken and refused, learned from
//! the provider's own answers. The provider decides what fits; no size is
//! assumed here. A request at least as large as one this endpoint refused for
//! the same model and window, and larger than every one it took, is known to
//! be refused again: its caller can cut the source instead of uploading it
//! whole once more. Sizes between the two bounds are still asked.
//!
//! The bounds are request body bytes of text requests. Tokens per byte vary
//! with the text, so a bound can be wrong for a much sparser one: a larger
//! request the provider takes lifts it. When persistent storage is enabled,
//! bounds also persist in [`Directory::JudgmentWindows`] keyed by SHA-256 of
//! `(endpoint, model, long)` with a 7-day TTL so one-shot CLI calls and
//! restarted MCP servers do not waste a live request re-learning window limits.
//!
//! A taken request's reported input tokens are its body's tokens and the
//! provider's own prompt, which no body shows. They bound that prompt from
//! above, so a request is priced at most what it can cost
//! ([`prompt_tokens_at_most_at`]), and from below: a token covers at least
//! one byte of the text sent, so the prompt is at least the tokens past the
//! body's bytes ([`Bounds::prompt_floor`]). The tokens a request reported
//! past that floor are its body's at most, which teaches what a body byte
//! costs here; with the provider's stated token window that sizes the
//! request a plan packs ([`request_bytes_at`]). Counting the prompt as body
//! made one small request (a learning request's prompt is most of it) size
//! every later one: on 2026-12-16 a 5,098-line file was planned as 21
//! requests that the provider billed 4.0k tokens each against its
//! 32k-a-question window.
//!
//! [`Directory::JudgmentWindows`]: octocode_runtime_base::cache::Directory::JudgmentWindows
use octocode_engine::stamp::{Link, settle_clock};
use octocode_runtime_base::cache::{CacheClass, CacheKey, CompressedCodec, Directory, Store};
use octocode_tools_shared::page_memo::{PageMemo, Proven, Watch};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const WINDOW_TTL: Duration = octocode_runtime_base::execution::RuntimeLimits::DEFAULT
    .capture_ttl
    .saturating_mul(7);

/// Persisted window entries expire after 7 days unless refreshed.
pub const WINDOW_TTL_SECS: u64 = WINDOW_TTL.as_secs();

const WINDOW_RETENTION: CacheClass = CacheClass::Volatile { ttl: WINDOW_TTL };

const NAMESPACE: &str = "judgment-windows";
const MEMORY_POLICY: &str = "memory";
const DISK_POLICY: &str = "disk";

/// Directory path under `home` for persisted provider window bounds.
#[must_use]
pub fn store_path(home: &Path) -> PathBuf {
    Directory::JudgmentWindows.path(home)
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bounds {
    /// The largest request taken.
    taken: usize,
    /// The smallest request refused as too large.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refused: Option<usize>,
    /// By question count, the fewest input tokens a taken request asking
    /// that many questions reported ([`prompt_tokens_at_most_at`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    least_tokens: BTreeMap<usize, u64>,
    /// By question count, the most input tokens a taken request asking that
    /// many questions reported past its body's bytes ([`Self::prompt_floor`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    least_prompt: BTreeMap<usize, u64>,
    /// Taken requests that can teach what a body byte costs, the densest
    /// [`MAX_BODIES`] kept ([`Self::body_density`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bodies: Vec<Taken>,
}

/// One taken request: its body bytes, its question count and the input
/// tokens it reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Taken {
    bytes: usize,
    questions: usize,
    tokens: u64,
}

/// Taken requests kept to learn a body byte's cost: the densest, since the
/// densest text seen sizes the requests.
const MAX_BODIES: usize = 16;

impl Bounds {
    fn weight(&self) -> usize {
        std::mem::size_of::<Self>()
            + (self.least_tokens.len() + self.least_prompt.len())
                * (std::mem::size_of::<usize>() + std::mem::size_of::<u64>() + 32)
            + self.bodies.len() * (std::mem::size_of::<Taken>() + 48)
    }

    /// The fewest tokens the provider's own prompt adds to a request asking
    /// `questions` questions: what a taken request asking as many or fewer
    /// reported past its body's bytes (a token covers at least one byte of
    /// the text sent, and more questions never shorten the prompt); 0 when
    /// none did.
    fn prompt_floor(&self, questions: usize) -> u64 {
        self.least_prompt
            .range(..=questions)
            .map(|(_, &tokens)| tokens)
            .max()
            .unwrap_or(0)
    }

    /// The tokens a byte of `taken`'s body cost at most: what it reported
    /// past the prompt's floor, over its bytes. `None` when that teaches
    /// nothing a byte bound does not (the request that set the floor itself,
    /// whose body the floor counts at a token a byte).
    #[expect(
        clippy::cast_precision_loss,
        reason = "a ratio of request sizes, far below f64's exact range"
    )]
    fn density(&self, taken: &Taken) -> Option<f64> {
        let body = taken
            .tokens
            .saturating_sub(self.prompt_floor(taken.questions));
        let bytes = u64::try_from(taken.bytes).unwrap_or(u64::MAX);
        (body > 0 && body < bytes).then(|| body as f64 / taken.bytes as f64)
    }

    /// The most tokens a body byte cost in any request kept: the densest
    /// text taken here. `None` before a request taught it.
    fn body_density(&self) -> Option<f64> {
        self.bodies
            .iter()
            .filter_map(|taken| self.density(taken))
            .max_by(f64::total_cmp)
    }

    /// Keep `taken` among the bodies, dropping the one that teaches least
    /// when they are past [`MAX_BODIES`].
    fn keep(&mut self, taken: Taken) {
        if self.bodies.contains(&taken) {
            return;
        }
        self.bodies.push(taken);
        if self.bodies.len() > MAX_BODIES {
            let least = (0..self.bodies.len()).min_by(|&a, &b| {
                let density = |at: usize| self.density(&self.bodies[at]).unwrap_or(-1.0);
                density(a).total_cmp(&density(b))
            });
            if let Some(least) = least {
                self.bodies.remove(least);
            }
        }
    }
}

/// What providers proved about their windows (a refusal is billed): never a
/// reused result, so a call with caching off (`storage.cache = false`) still
/// learns from it and sends no request already refused.
static MEMORY_BOUNDS: PageMemo<Bounds> = PageMemo::new();
static DISK_BOUNDS: PageMemo<Proven<Option<Bounds>>> = PageMemo::new();

#[cfg(test)]
pub(crate) fn evict_disk_cache_for_test(dir: &Path) {
    let prefix = format!("{}:", dir.display());
    for snapshot in DISK_BOUNDS.contents().0 {
        if snapshot.starts_with(&prefix) {
            DISK_BOUNDS.evict(&snapshot);
        }
    }
}

fn window_hash(endpoint: &str, model: &str, long: bool) -> String {
    let flag = if long { "1" } else { "0" };
    octocode_engine::digest::sha256(format!("{endpoint}\0{model}\0{flag}").as_bytes())
}

fn cache_key(hash: &str) -> CacheKey {
    CacheKey {
        namespace: NAMESPACE.to_owned(),
        scope: "v1".to_owned(),
        resource: hash.to_owned(),
    }
}

fn disk_memo_key(dir: &Path, hash: &str) -> String {
    format!("{}:{hash}", dir.display())
}

fn disk_store(dir: &Path) -> Store<Bounds, CompressedCodec> {
    Store::new(Directory::JudgmentWindows.budget(), Some(dir.to_path_buf()))
}

fn capture_entry_watch(
    dir: &Path,
    entry_lock: Option<&Path>,
) -> Option<octocode_engine::stamp::Proof> {
    if !dir.is_dir() {
        return None;
    }
    let rules = entry_lock
        .map(Path::to_path_buf)
        .into_iter()
        .collect::<Vec<_>>();
    Watch {
        root: dir,
        sources: &[],
        rules: &rules,
        markers: &[],
    }
    .capture(Link::Itself, Some(settle_clock()))
}

fn read_bounds<T>(
    store: Option<&Path>,
    endpoint: &str,
    model: &str,
    long: bool,
    read: impl FnOnce(&Bounds) -> T,
) -> T {
    let hash = window_hash(endpoint, model, long);
    let Some(dir) = store else {
        let cached = MEMORY_BOUNDS
            .get(&hash, MEMORY_POLICY, Clone::clone)
            .unwrap_or_default();
        return read(&cached);
    };
    let memo_key = disk_memo_key(dir, &hash);
    if let Some(cached) = DISK_BOUNDS.current(&memo_key, DISK_POLICY) {
        return match cached.as_ref() {
            Some(bounds) => read(bounds),
            None => read(&Bounds::default()),
        };
    }
    let backing = disk_store(dir);
    let key = cache_key(&hash);
    let loaded = backing.get(&key).map(|hit| (*hit.value).clone());
    let entry_file = octocode_runtime_base::cache::Disk::new(dir.to_path_buf()).file(&key);
    let proof = if dir.is_dir() {
        if entry_file.exists() {
            Watch {
                root: dir,
                sources: std::slice::from_ref(&entry_file),
                rules: &[],
                markers: &[],
            }
            .capture(Link::Itself, Some(settle_clock()))
        } else {
            capture_entry_watch(dir, Some(&entry_file))
        }
    } else {
        None
    };
    if let Some(proof) = proof {
        let weight = loaded
            .as_ref()
            .map_or(std::mem::size_of::<Option<Bounds>>(), Bounds::weight);
        DISK_BOUNDS.put_proven(
            memo_key,
            DISK_POLICY.to_owned(),
            weight,
            proof,
            Arc::new(loaded.clone()),
        );
    }
    match &loaded {
        Some(bounds) => read(bounds),
        None => read(&Bounds::default()),
    }
}

fn mutate_bounds(
    store: Option<&Path>,
    endpoint: &str,
    model: &str,
    long: bool,
    mutate: impl FnOnce(&mut Bounds),
) {
    let hash = window_hash(endpoint, model, long);
    let Some(dir) = store else {
        let mut current = MEMORY_BOUNDS
            .get(&hash, MEMORY_POLICY, Clone::clone)
            .unwrap_or_default();
        mutate(&mut current);
        let weight = current.weight();
        MEMORY_BOUNDS.put(hash, MEMORY_POLICY.to_owned(), weight, current);
        return;
    };
    if octocode_io::atomic::create_private_dir_all(dir).is_err() {
        return;
    }
    let backing = disk_store(dir);
    let key = cache_key(&hash);
    let memo_key = disk_memo_key(dir, &hash);
    DISK_BOUNDS.evict(&memo_key);
    let _ = backing.with_entry_lock(&key, || {
        let mut merged = backing
            .get(&key)
            .map(|hit| (*hit.value).clone())
            .unwrap_or_default();
        mutate(&mut merged);
        let bytes = serde_json::to_vec(&merged).map_or(merged.weight(), |encoded| encoded.len());
        let _ = backing.put_confirmed(key.clone(), merged, bytes, WINDOW_RETENTION);
    });
}

/// The window took a request of `bytes` asking `questions` questions,
/// reported as `input_tokens`.
#[cfg(test)]
pub(crate) fn took(
    endpoint: &str,
    model: &str,
    long: bool,
    bytes: usize,
    questions: usize,
    input_tokens: Option<u64>,
) {
    took_at(None, endpoint, model, long, bytes, questions, input_tokens);
}

pub(crate) fn took_at(
    store: Option<&Path>,
    endpoint: &str,
    model: &str,
    long: bool,
    bytes: usize,
    questions: usize,
    input_tokens: Option<u64>,
) {
    mutate_bounds(store, endpoint, model, long, |bounds| {
        bounds.taken = bounds.taken.max(bytes);
        if let Some(tokens) = input_tokens.filter(|_| questions > 0) {
            let least = bounds.least_tokens.entry(questions).or_insert(tokens);
            *least = (*least).min(tokens);
        }
        if let Some(tokens) = input_tokens.filter(|tokens| *tokens > 0 && bytes > 0) {
            let past = tokens.saturating_sub(u64::try_from(bytes).unwrap_or(u64::MAX));
            if past > 0 {
                let floor = bounds.least_prompt.entry(questions).or_insert(past);
                *floor = (*floor).max(past);
            }
            bounds.keep(Taken {
                bytes,
                questions,
                tokens,
            });
        }
    });
}

/// The request size a window of `stated_tokens` can be sent asking
/// `questions` questions: how many body bytes it holds beside the
/// provider's own prompt at the densest body seen here
/// ([`Bounds::body_density`], past [`Bounds::prompt_floor`]; with none seen,
/// one token per byte, since a token covers at least one byte of the text
/// sent), never past the smallest refusal, and at least the largest take
/// below it. `learned`: whether a reported token count, not the one-byte
/// bound, sized it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestFit {
    pub bytes: usize,
    pub learned: bool,
}

#[cfg(test)]
pub(crate) fn request_bytes(
    endpoint: &str,
    model: &str,
    long: bool,
    stated_tokens: u64,
    questions: usize,
) -> RequestFit {
    request_bytes_at(None, endpoint, model, long, stated_tokens, questions)
}

pub(crate) fn request_bytes_at(
    store: Option<&Path>,
    endpoint: &str,
    model: &str,
    long: bool,
    stated_tokens: u64,
    questions: usize,
) -> RequestFit {
    read_bounds(store, endpoint, model, long, |bounds| {
        let stated = usize::try_from(stated_tokens).unwrap_or(usize::MAX);
        let density = bounds.body_density();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a positive byte count well inside usize, rounded down"
        )]
        let by_tokens = density.map_or(stated, |density| {
            let body = stated_tokens.saturating_sub(bounds.prompt_floor(questions));
            (body as f64 / density).floor() as usize
        });
        let mut bytes = by_tokens;
        if let Some(refused) = bounds.refused.filter(|refused| *refused > bounds.taken) {
            bytes = bytes.min(refused.saturating_sub(1));
        }
        if bounds.refused.is_none_or(|refused| bounds.taken < refused) {
            bytes = bytes.max(bounds.taken);
        }
        RequestFit {
            bytes,
            learned: density.is_some(),
        }
    })
}

/// The most input tokens the provider's own prompt can add to a request
/// asking `questions` questions: what no request body shows, so a request is
/// priced at most its body bytes (a token covers at least one byte of the
/// text sent) plus this. A taken request's reported tokens `T` are its prompt
/// and its body's, so its prompt is at most `T`; a prompt that costs a fixed
/// part per request and per question is then at most `T` for as many
/// questions or fewer, and `T` scaled by the ratio for more. The least such
/// bound over the requests taken here; `None` before any was taken, when
/// nothing bounds it.
#[cfg(test)]
pub(crate) fn prompt_tokens_at_most(
    endpoint: &str,
    model: &str,
    long: bool,
    questions: usize,
) -> Option<u64> {
    prompt_tokens_at_most_at(None, endpoint, model, long, questions)
}

pub(crate) fn prompt_tokens_at_most_at(
    store: Option<&Path>,
    endpoint: &str,
    model: &str,
    long: bool,
    questions: usize,
) -> Option<u64> {
    read_bounds(store, endpoint, model, long, |bounds| {
        bounds
            .least_tokens
            .iter()
            .map(|(&asked, &tokens)| {
                if questions <= asked {
                    tokens
                } else {
                    let (questions, asked) = (
                        u64::try_from(questions).unwrap_or(u64::MAX),
                        u64::try_from(asked).unwrap_or(u64::MAX),
                    );
                    tokens.saturating_mul(questions).div_ceil(asked)
                }
            })
            .min()
    })
}

/// The window refused a request of `bytes` as too large.
#[cfg(test)]
pub(crate) fn refused(endpoint: &str, model: &str, long: bool, bytes: usize) {
    refused_at(None, endpoint, model, long, bytes);
}

pub(crate) fn refused_at(
    store: Option<&Path>,
    endpoint: &str,
    model: &str,
    long: bool,
    bytes: usize,
) {
    mutate_bounds(store, endpoint, model, long, |bounds| {
        bounds.refused = Some(bounds.refused.map_or(bytes, |known| known.min(bytes)));
    });
}

/// Whether the window is known to refuse a request of `bytes`.
#[cfg(test)]
pub(crate) fn refuses(endpoint: &str, model: &str, long: bool, bytes: usize) -> bool {
    refuses_at(None, endpoint, model, long, bytes)
}

pub(crate) fn refuses_at(
    store: Option<&Path>,
    endpoint: &str,
    model: &str,
    long: bool,
    bytes: usize,
) -> bool {
    read_bounds(store, endpoint, model, long, |bounds| {
        bytes > bounds.taken && bounds.refused.is_some_and(|refused| bytes >= refused)
    })
}

#[cfg(test)]
mod tests;
