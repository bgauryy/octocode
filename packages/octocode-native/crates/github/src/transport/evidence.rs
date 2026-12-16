//! What one request observed from GitHub: every answer it was sent and the
//! facts it learned on the way (a followed rename, a repository's canonical
//! name, an owner's listing route). A fresh request only records; a request
//! that resumes an issued continuation is seeded with the evidence that
//! continuation owns and answers a recorded request from it, sending
//! nothing, so the evidence it hands on is what its own cursors own.
use bytes::Bytes;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, SET_COOKIE};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use url::Url;

use super::{HttpMethod, RequestSpec, ResponsePage};
use crate::{ProviderError, ProviderErrorKind};

/// An answer's text as the bytes it arrived in. A clone shares them, so the page
/// a request read, its saved answer and the evidence a continuation owns hold
/// one allocation, however long each lives. Written as a JSON string.
#[derive(Clone, Default, Eq, PartialEq)]
pub struct AnswerBody(Bytes);

impl AnswerBody {
    /// `None` when `bytes` are not UTF-8.
    pub fn from_utf8(bytes: Bytes) -> Option<Self> {
        std::str::from_utf8(&bytes).is_ok().then_some(Self(bytes))
    }

    pub fn as_str(&self) -> &str {
        // SAFETY: every value holds UTF-8: `from_utf8` checks its bytes, the
        // `String` and `&str` conversions (and so deserialization) take a
        // string's, the default is empty, and the bytes are never changed.
        unsafe { std::str::from_utf8_unchecked(&self.0) }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<String> for AnswerBody {
    fn from(text: String) -> Self {
        Self(Bytes::from(text))
    }
}

impl From<&str> for AnswerBody {
    fn from(text: &str) -> Self {
        Self(Bytes::copy_from_slice(text.as_bytes()))
    }
}

impl std::fmt::Debug for AnswerBody {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_str().fmt(formatter)
    }
}

impl PartialEq<str> for AnswerBody {
    fn eq(&self, other: &str) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl PartialEq<&str> for AnswerBody {
    fn eq(&self, other: &&str) -> bool {
        self == *other
    }
}

impl PartialEq<String> for AnswerBody {
    fn eq(&self, other: &String) -> bool {
        self == other.as_str()
    }
}

impl Serialize for AnswerBody {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for AnswerBody {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::from)
    }
}

/// One answered request as text: GitHub's REST and GraphQL answers are
/// JSON or a file's raw text; a body that is not UTF-8 is never retained.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProviderAnswer {
    /// The request it answers ([`request_key`]).
    pub request: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: AnswerBody,
    pub next: Option<String>,
    /// GitHub's definitive answer that the resource does not exist (a
    /// route probe, a missing path at a pinned commit).
    pub not_found: Option<ProviderError>,
}

/// The answers and facts one request observed, in request order.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProviderEvidence {
    pub answers: Vec<ProviderAnswer>,
    /// Request-scoped facts by name ([`Journal::note`]).
    pub notes: BTreeMap<String, String>,
}

impl ProviderEvidence {
    pub fn is_empty(&self) -> bool {
        self.answers.is_empty() && self.notes.is_empty()
    }

    /// About how many bytes the evidence holds.
    pub fn bytes(&self) -> usize {
        let answers = self.answers.iter().map(|answer| {
            answer.request.len()
                + answer.body.len()
                + answer.next.as_ref().map_or(0, String::len)
                + answer
                    .headers
                    .iter()
                    .map(|(name, value)| name.len() + value.len())
                    .sum::<usize>()
        });
        let notes = self
            .notes
            .iter()
            .map(|(name, value)| name.len() + value.len());
        answers.chain(notes).sum()
    }
}

/// The identity of a request: method, URL, a digest of every request header,
/// its body (a GraphQL query and its variables), and the file it reads when its
/// URL names none. Header values stay private. Only the file can hold a line
/// break: the digest and JSON body each occupy one line.
pub(super) fn request_key(spec: &RequestSpec) -> String {
    let method = match spec.method {
        HttpMethod::Get => "GET",
        HttpMethod::Head => "HEAD",
        HttpMethod::Post => "POST",
    };
    use std::fmt::Write;
    let headers = header_digest(&spec.headers);
    let mut key = format!("{method} {}\nheaders-sha256:{headers}\n", spec.url);
    if let Some(body) = &spec.body {
        // The fmt::Write implementation for String is infallible.
        let _ = write!(key, "{body}");
    }
    if let Some(file) = &spec.file {
        key.push('\n');
        key.push_str(file);
    }
    key
}

// Only the identity of an empty set is shared across requests. No URL,
// body, user-supplied header or credential enters this process-wide cell.
fn header_digest(headers: &HeaderMap) -> std::borrow::Cow<'static, str> {
    const DOMAIN: &[u8] = b"octocode-request-headers-v1";
    static EMPTY: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| hex::encode(Sha256::digest(DOMAIN)));
    if headers.is_empty() {
        return std::borrow::Cow::Borrowed(&EMPTY);
    }
    let mut headers = headers.iter().collect::<Vec<_>>();
    // Header names are canonical already. Stable sorting preserves repeated
    // values' order while making different names' insertion order irrelevant.
    headers.sort_by(|left, right| left.0.as_str().cmp(right.0.as_str()));
    let mut digest = Sha256::new();
    digest.update(DOMAIN);
    for (name, value) in headers {
        let name = name.as_str().as_bytes();
        let value = value.as_bytes();
        digest.update((name.len() as u64).to_le_bytes());
        digest.update(name);
        digest.update((value.len() as u64).to_le_bytes());
        digest.update(value);
    }
    std::borrow::Cow::Owned(hex::encode(digest.finalize()))
}

/// The file a request reads when its URL names none, from its [`request_key`].
#[must_use]
pub fn requested_file(request: &str) -> Option<&str> {
    request.splitn(4, '\n').nth(3)
}

/// A saved answer as the page it answers with.
pub(super) fn page_of(answer: &ProviderAnswer) -> ResponsePage {
    ResponsePage {
        status: answer.status,
        headers: answer
            .headers
            .iter()
            .filter_map(|(name, value)| {
                Some((
                    HeaderName::from_bytes(name.as_bytes()).ok()?,
                    HeaderValue::from_str(value).ok()?,
                ))
            })
            .collect::<HeaderMap>(),
        body: answer.body.0.clone(),
        next: answer
            .next
            .as_deref()
            .and_then(|next| Url::parse(next).ok()),
        redirected: false,
    }
}

/// `page` as the text answer to `request`; `None` when it is not text (a
/// body that is not UTF-8 is never retained). A cookie is never kept.
pub(super) fn answer_of(request: &str, page: &ResponsePage) -> Option<ProviderAnswer> {
    Some(ProviderAnswer {
        request: request.to_owned(),
        status: page.status,
        headers: page
            .headers
            .iter()
            .filter(|(name, _)| *name != SET_COOKIE)
            .map(|(name, value)| Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned())))
            .collect::<Option<Vec<_>>>()?,
        body: AnswerBody::from_utf8(page.body.clone())?,
        next: page.next.as_ref().map(Url::to_string),
        not_found: None,
    })
}

/// The fact naming when the answer to `request` (a request key) that
/// answered without asking was observed: it travels with that answer.
fn reused_note(request: &str) -> String {
    format!("reusedAt:{request}")
}

struct Recorded {
    request: Arc<str>,
    answer: Result<ResponsePage, ProviderError>,
}

/// Keep the observed request order, while new requests need no scan of all
/// earlier pages. Keys share their allocation with the ordered entries.
#[derive(Default)]
struct RecordedPages {
    requests: HashSet<Arc<str>>,
    answers: Vec<Recorded>,
}

/// One request's journal; clones of its [`super::RequestContext`] share it.
#[derive(Default)]
pub(crate) struct Journal {
    saved: Option<Arc<ProviderEvidence>>,
    /// Only still-usable saved entries are indexed: forgetting a replayed
    /// response must prevent another replay of the same unreadable body.
    saved_requests: Mutex<HashMap<String, usize>>,
    recorded: Mutex<RecordedPages>,
    notes: Mutex<BTreeMap<String, String>>,
    /// When each answer this request used without asking was observed, by
    /// request key: this request's own uses, never what it resumed.
    reused: Mutex<BTreeMap<String, u64>>,
}

impl Journal {
    /// A journal resuming `saved`: its facts hold from the start, and its
    /// answers answer the requests they recorded.
    pub(crate) fn resuming(saved: Arc<ProviderEvidence>) -> Self {
        let mut saved_requests = HashMap::with_capacity(saved.answers.len());
        for (index, answer) in saved.answers.iter().enumerate() {
            saved_requests
                .entry(answer.request.clone())
                .or_insert(index);
        }
        Self {
            notes: Mutex::new(saved.notes.clone()),
            saved: Some(saved),
            saved_requests: Mutex::new(saved_requests),
            recorded: Mutex::default(),
            reused: Mutex::default(),
        }
    }

    /// The saved answer recorded for `request` (a [`request_key`]).
    fn saved_answer(&self, request: &str) -> Option<&ProviderAnswer> {
        let saved = self.saved.as_ref()?;
        let index = *self
            .saved_requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(request)?;
        saved.answers.get(index)
    }

    /// Whether a saved answer answers `spec`: [`Self::replay`] sends nothing
    /// to the provider for it.
    pub(crate) fn answers(&self, spec: &RequestSpec) -> bool {
        self.saved.is_some() && self.saved_answer(&request_key(spec)).is_some()
    }

    /// The saved answer to `spec`, recorded again as this request's own.
    pub(crate) fn replay(&self, spec: &RequestSpec) -> Option<Result<ResponsePage, ProviderError>> {
        self.saved.as_ref()?;
        let request = request_key(spec);
        let answer = self.saved_answer(&request)?;
        // A replayed answer is as old as the reuse that first answered it.
        if let Some(observed) = self
            .note(&reused_note(&request))
            .and_then(|observed| observed.parse().ok())
        {
            self.use_reused(&request, observed);
        }
        if let Some(error) = &answer.not_found {
            self.push(request, Err(error.clone()));
            return Some(Err(error.clone()));
        }
        let page = page_of(answer);
        self.push(request, Ok(page.clone()));
        Some(Ok(page))
    }

    /// Record `page` as the answer this request saw for `spec`: what a
    /// continuation it issues owns, however the page was obtained. A body
    /// its caller stores itself ([`RequestSpec::kept_by_caller`]) is not
    /// recorded: the caller's copy is its only store.
    pub(crate) fn record_page(&self, spec: &RequestSpec, page: &ResponsePage) {
        self.record_response(spec, page, false);
    }

    /// An origin response clears any older reuse timestamp. Derive the
    /// identity once, even if both the journal and freshness need it.
    pub(super) fn record_response(&self, spec: &RequestSpec, page: &ResponsePage, asked: bool) {
        if spec.kept_by_caller && !asked {
            return;
        }
        let key = request_key(spec);
        if asked {
            self.record_answered_now(&key);
        }
        if !spec.kept_by_caller {
            self.push(key, Ok(page.clone()));
        }
    }

    /// Only a definitive miss travels in continuation evidence.
    pub(super) fn record_missing(&self, spec: &RequestSpec, error: &ProviderError) {
        if error.kind == ProviderErrorKind::NotFound {
            self.push(request_key(spec), Err(error.clone()));
        }
    }

    /// Drop the answer recorded for `spec`: an answer that reported a
    /// failure inside a success status (GraphQL `errors`) may answer
    /// differently when asked again, so a continuation asks again.
    pub(crate) fn forget(&self, spec: &RequestSpec) {
        let request = request_key(spec);
        self.saved_requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&request);
        let mut recorded = self.recorded.lock().unwrap_or_else(PoisonError::into_inner);
        if recorded.requests.remove(request.as_str()) {
            recorded
                .answers
                .retain(|entry| entry.request.as_ref() != request);
        }
    }

    /// The last answer to a request stands (a GraphQL request retried after
    /// an answer with errors keeps its retry's answer).
    fn push(&self, request: String, answer: Result<ResponsePage, ProviderError>) {
        let mut recorded = self.recorded.lock().unwrap_or_else(PoisonError::into_inner);
        let request: Arc<str> = request.into();
        if recorded.requests.replace(Arc::clone(&request)).is_some() {
            recorded.answers.retain(|entry| entry.request != request);
        }
        recorded.answers.push(Recorded { request, answer });
    }

    pub(crate) fn note(&self, name: &str) -> Option<String> {
        self.notes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
            .cloned()
    }

    pub(crate) fn set_note(&self, name: String, value: String) {
        self.notes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name, value);
    }

    pub(crate) fn remove_note(&self, name: &str) {
        self.notes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(name);
    }

    /// The answer to `request` (a request key), observed at `observed_ms`,
    /// answered this request without asking: its continuation's replay of
    /// that answer states the same moment ([`Self::replay`]).
    pub(crate) fn record_reused(&self, request: &str, observed_ms: u64) {
        let oldest = self.use_reused(request, observed_ms);
        self.set_note(reused_note(request), oldest.to_string());
    }

    /// The origin answered `request` just now: no reuse is stated for it,
    /// here or in a continuation.
    pub(crate) fn record_answered_now(&self, request: &str) {
        self.reused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(request);
        self.remove_note(&reused_note(request));
    }

    /// When the oldest answer this request used without asking was observed.
    pub(crate) fn reused_since(&self) -> Option<u64> {
        self.reused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .min()
            .copied()
    }

    /// Count `request`'s answer, observed at `observed_ms`, among this
    /// request's own reuses; returns the oldest moment it holds for it.
    fn use_reused(&self, request: &str, observed_ms: u64) -> u64 {
        let mut reused = self.reused.lock().unwrap_or_else(PoisonError::into_inner);
        let oldest = reused
            .get(request)
            .map_or(observed_ms, |&known| known.min(observed_ms));
        reused.insert(request.to_owned(), oldest);
        oldest
    }

    /// What this request observed so far: its text answers (a cookie is
    /// never kept) and its facts.
    pub(crate) fn evidence(&self) -> ProviderEvidence {
        let recorded = self.recorded.lock().unwrap_or_else(PoisonError::into_inner);
        ProviderEvidence {
            answers: recorded
                .answers
                .iter()
                .filter_map(|Recorded { request, answer }| match answer {
                    Ok(page) => answer_of(request, page),
                    Err(error) => Some(ProviderAnswer {
                        request: request.to_string(),
                        status: error.status.unwrap_or(404),
                        headers: Vec::new(),
                        body: AnswerBody::default(),
                        next: None,
                        not_found: Some(error.clone()),
                    }),
                })
                .collect(),
            notes: self
                .notes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        }
    }
}

#[cfg(test)]
mod tests;
