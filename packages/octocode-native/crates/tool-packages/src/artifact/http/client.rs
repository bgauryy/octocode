//! Registry reads decode directly into the representation the caller needs.
use super::super::util::invalid;
use super::super::{ArtifactError, ReleaseTags};
use super::{ArtifactHttp, ArtifactHttpRequest, ArtifactHttpResponse, BodySink, DnsPin};
use crate::artifact::query::artifact_type;
use crate::artifact::{CallShare, Shared, SharedBody};
use octocode_contract_types::ArtifactType;
use octocode_github::{
    AnswerBody, Partition, ProviderAnswer, ProviderErrorKind, Reuse, SEARCH_REUSE_WINDOW,
    SavedAnswer, SavedAnswers, worth_keeping,
};
use octocode_io::budget::RequestBudget;
use octocode_providers::saved_answers::ReusedSince;
use secrecy::SecretString;
use url::Url;

pub(crate) struct RegistryClient<'a> {
    pub http: &'a dyn ArtifactHttp,
    pub budget: &'a RequestBudget,
    pub tags: Option<&'a dyn ReleaseTags>,
    /// Answers kept across calls, under the registry and exact credential.
    pub answers: Option<&'a dyn SavedAnswers>,
    pub reused: &'a ReusedSince,
    /// The reads this call's rows share ([`CallShare`]); `None` shares none.
    pub share: Option<&'a CallShare>,
    /// How long the registry answers this call read stand.
    pub lifetime: RegistryLifetime,
}

/// How long the registry answers a call read still stand on the lifetime
/// their registry stated (`max-age`): until the earliest of them expires,
/// none once one stands on no stated lifetime. What is derived from those
/// answers, a release tag found missing, stands no longer
/// ([`RegistryClient::absent_lifetime`]).
#[derive(Default)]
pub(crate) struct RegistryLifetime(std::sync::Mutex<Option<u64>>);

impl RegistryLifetime {
    /// A registry answer this call read stands `left` longer from now
    /// (`None`: on no stated lifetime).
    pub(crate) fn stands(&self, left: Option<std::time::Duration>) {
        let now = now_millis();
        let until = left.map_or(now, |left| {
            now.saturating_add(u64::try_from(left.as_millis()).unwrap_or(u64::MAX))
        });
        let mut earliest = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *earliest = Some(earliest.map_or(until, |earliest| earliest.min(until)));
    }

    /// How long from now every registry answer this call read still stands;
    /// `None` when one no longer does, or none was read.
    #[cfg_attr(
        octocode_clippy_ratchet,
        expect(
            clippy::disallowed_methods,
            reason = "Converts the registry's stated lifetime in Unix milliseconds, not a work limit"
        )
    )]
    fn left(&self) -> Option<std::time::Duration> {
        let earliest = (*self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner))?;
        let left = earliest.checked_sub(now_millis())?;
        (left > 0).then(|| std::time::Duration::from_millis(left))
    }
}

/// How a kept registry answer may answer a later read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Reread {
    /// On the lifetime the registry stated, or a validator it confirms; an
    /// answer that states neither answers within [`SEARCH_REUSE_WINDOW`] of
    /// being observed, disclosed ([`Reuse::Window`]), as a search does.
    Registry,
    /// A count (weekly downloads): within [`SEARCH_REUSE_WINDOW`] of being
    /// observed whatever freshness it states, disclosed. npm's CDN serves its
    /// counts with an `Age` past their own `max-age`, so no stated lifetime
    /// ever lets one answer again, and a validator would ask every call.
    Counts,
}

impl Reread {
    fn reuse(self, kept: &SavedAnswer, now_ms: u64) -> Reuse {
        let reuse = kept.reuse(false, Some(SEARCH_REUSE_WINDOW), now_ms);
        match (self, &reuse) {
            (Self::Counts, Reuse::Ask(..) | Reuse::Spent) if kept.allows_stale() => {
                match kept.search_reuse(SEARCH_REUSE_WINDOW, now_ms) {
                    Reuse::Window => Reuse::Window,
                    _ => reuse,
                }
            }
            _ => reuse,
        }
    }
}

/// A view a read takes of a registry document ([`super::super::view`]):
/// only what its rows read. What is kept of a document read through a view
/// is that view, under its `name`: a large document is kept as the little a
/// row reads of it and decoded once, and a kept view never answers a read
/// of the whole document or of another view.
#[derive(Clone, Copy)]
pub(crate) struct View {
    pub(crate) name: &'static str,
    pub(crate) decode: fn(&[u8]) -> Option<serde_json::Value>,
}

/// A registry answer as [`RegistryClient::answer`] got it.
pub(crate) struct Answered {
    retry_after: Option<u32>,
    pub status: u16,
    pub body: Body,
    /// Where a body the registry just sent is kept (scope, identity); `None`
    /// for a kept answer.
    fetched: Option<(String, String)>,
    /// The view of a 2xx body just sent, read through a [`View`]; `None`
    /// when it did not decode, or for a kept answer (a kept view's body is
    /// the view).
    viewed: Option<serde_json::Value>,
}

impl Answered {
    fn kept(kept: SavedAnswer) -> Self {
        Self {
            retry_after: None,
            status: kept.answer.status,
            body: Body::Kept(Box::new(kept)),
            fetched: None,
            viewed: None,
        }
    }
}

/// An answer's body: kept, or just sent, shared with the call's other
/// askers and with the answer kept from it ([`Shared`]).
pub(crate) enum Body {
    /// Boxed: a saved answer carries its headers and request beside the body.
    Kept(Box<SavedAnswer>),
    Sent(SharedBody),
}

impl Body {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Self::Kept(kept) => kept.answer.body.as_bytes(),
            Self::Sent(body) => body.bytes(),
        }
    }
}

/// Whether an answer of `status` with `headers` is worth keeping: a 200
/// something can vouch for later (a lifetime, a validator, or
/// [`SEARCH_REUSE_WINDOW`] when it states neither), or a 404 or 410 the
/// registry itself states a lifetime for (deps.dev and npm do).
fn keepable(status: u16, headers: &[(String, String)]) -> bool {
    match status {
        200 => worth_keeping(headers, false, Some(SEARCH_REUSE_WINDOW)),
        404 | 410 => stated_lifetime(headers).is_some(),
        _ => false,
    }
}

/// Whether [`SEARCH_REUSE_WINDOW`] is what lets an answer with `headers`
/// answer again: it states no lifetime and no validator.
fn window_applies(headers: &[(String, String)]) -> bool {
    !worth_keeping(headers, false, None)
}

/// How much of [`SEARCH_REUSE_WINDOW`] `kept` has left at `now_ms`.
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "Converts the recorded receipt timestamp in Unix milliseconds, not a work limit"
    )
)]
fn window_left(kept: &SavedAnswer, now_ms: u64) -> Option<std::time::Duration> {
    let age = std::time::Duration::from_millis(now_ms.saturating_sub(kept.observed_ms));
    SEARCH_REUSE_WINDOW
        .checked_sub(age)
        .filter(|left| !left.is_zero())
}

#[cfg(test)]
static NOT_REUSED: ReusedSince = ReusedSince::new();

#[cfg(test)]
impl<'a> RegistryClient<'a> {
    pub(crate) fn new(http: &'a dyn ArtifactHttp, budget: &'a RequestBudget) -> Self {
        Self {
            http,
            budget,
            tags: None,
            answers: None,
            reused: &NOT_REUSED,
            share: None,
            lifetime: RegistryLifetime::default(),
        }
    }
}

impl RegistryClient<'_> {
    /// How long a release tag GitHub found missing may be kept missing: as
    /// long as the registry answers that named the release stand
    /// ([`RegistryLifetime`]), so a tag pushed since is found once they are
    /// asked again.
    pub(crate) fn absent_lifetime(&self) -> Option<std::time::Duration> {
        self.lifetime.left()
    }

    /// Decode a current JSON answer. DNS pins and credentials belong to this
    /// request, and no answer survives its execution scope.
    pub(crate) async fn json(
        &self,
        artifact_type: ArtifactType,
        url: Url,
        not_found_is_empty: bool,
        authorization: Option<SecretString>,
        dns_pin: Option<DnsPin>,
        accept: &'static str,
    ) -> Result<Option<serde_json::Value>, ArtifactError> {
        let request = ArtifactHttpRequest {
            url,
            accept,
            authorization,
            dns_pin,
            validator: None,
        };
        self.read(
            artifact_type,
            request,
            not_found_is_empty,
            Reread::Registry,
            |bytes| serde_json::from_slice(bytes).ok(),
        )
        .await
    }

    /// A count the registry publishes (downloads): answers again within
    /// [`SEARCH_REUSE_WINDOW`] of being observed whatever freshness it states
    /// ([`Reread::Counts`]), as a search does.
    pub(crate) async fn counts(
        &self,
        artifact_type: ArtifactType,
        url: Url,
    ) -> Result<Option<serde_json::Value>, ArtifactError> {
        let request = ArtifactHttpRequest {
            url,
            accept: super::JSON,
            authorization: None,
            dns_pin: None,
            validator: None,
        };
        self.read(artifact_type, request, true, Reread::Counts, |bytes| {
            serde_json::from_slice(bytes).ok()
        })
        .await
    }

    /// Only the `view` a caller reads of a document, decoded without
    /// building the rest, and kept as that view ([`View`]).
    pub(crate) async fn json_view(
        &self,
        artifact_type: ArtifactType,
        url: Url,
        not_found_is_empty: bool,
        authorization: Option<SecretString>,
        dns_pin: Option<DnsPin>,
        accept: &'static str,
        view: View,
    ) -> Result<Option<serde_json::Value>, ArtifactError> {
        let request = ArtifactHttpRequest {
            url,
            accept,
            authorization,
            dns_pin,
            validator: None,
        };
        let Answered {
            retry_after,
            status,
            body,
            fetched,
            viewed,
        } = self.answer(request, Reread::Registry, Some(view)).await?;
        match status {
            200..=299 => {}
            404 if not_found_is_empty => return Ok(None),
            status => {
                return Err(registry_error(
                    artifact_type,
                    status,
                    body.bytes(),
                    retry_after,
                ));
            }
        }
        let value = match (viewed, &body) {
            (Some(value), _) => Some(value),
            // What is kept of a view is the view itself.
            (None, Body::Kept(_)) => serde_json::from_slice(body.bytes()).ok(),
            // The view could not read what was just sent ([`Self::answer`]).
            (None, Body::Sent(_)) => None,
        };
        value.map(Some).ok_or_else(|| {
            if let (Some(store), Some((scope, identity))) = (self.answers, fetched) {
                store.forget(&scope, &identity);
            }
            invalid(artifact_type)
        })
    }

    pub(crate) async fn text(
        &self,
        artifact_type: ArtifactType,
        url: Url,
        not_found_is_empty: bool,
    ) -> Result<Option<String>, ArtifactError> {
        let request = ArtifactHttpRequest {
            url,
            accept: "application/xml",
            authorization: None,
            dns_pin: None,
            validator: None,
        };
        self.read(
            artifact_type,
            request,
            not_found_is_empty,
            Reread::Registry,
            |bytes| std::str::from_utf8(bytes).ok().map(str::to_owned),
        )
        .await
    }

    /// A decoded answer to `request`: a kept one when it may answer again
    /// ([`Self::answer`]), else the registry's.
    async fn read<T>(
        &self,
        artifact_type: ArtifactType,
        request: ArtifactHttpRequest,
        not_found_is_empty: bool,
        reread: Reread,
        decode: impl FnOnce(&[u8]) -> Option<T>,
    ) -> Result<Option<T>, ArtifactError> {
        let Answered {
            retry_after,
            status,
            body,
            fetched,
            ..
        } = self.answer(request, reread, None).await?;
        match status {
            200..=299 => {}
            404 if not_found_is_empty => return Ok(None),
            status => {
                return Err(registry_error(
                    artifact_type,
                    status,
                    body.bytes(),
                    retry_after,
                ));
            }
        }
        decode(body.bytes()).map(Some).ok_or_else(|| {
            // A successful replacement supersedes the old representation even
            // when its body cannot be decoded by this caller.
            if let (Some(store), Some((scope, identity))) = (self.answers, fetched) {
                store.forget(&scope, &identity);
            }
            invalid(artifact_type)
        })
    }

    /// One read answered from a kept answer, nothing sent.
    fn count_reused(&self) {
        if let Some(stats) = self.budget.stats() {
            stats.count_reused();
        }
    }

    /// The answer to `request`, whatever its status: a kept one when it may
    /// answer again (the origin's lifetime, a validator the origin confirmed,
    /// or, for an answer that states neither, [`SEARCH_REUSE_WINDOW`],
    /// disclosed), else the registry's, kept for a later read when something
    /// can vouch for it ([`Self::keep`]).
    pub(crate) async fn answer(
        &self,
        request: ArtifactHttpRequest,
        reread: Reread,
        view: Option<View>,
    ) -> Result<Answered, ArtifactError> {
        let scope = request_scope(&request);
        let identity = match view {
            Some(view) => format!("{}\nview {}", request_identity(&request), view.name),
            None => request_identity(&request),
        };
        let mut kept = self.kept(&scope, &identity);
        let mut request = request;
        if let Some(saved) = kept.take() {
            let now = now_millis();
            let success = (200..300).contains(&saved.answer.status);
            match reread.reuse(&saved, now) {
                Reuse::Pinned | Reuse::Fresh => {
                    self.count_reused();
                    if success {
                        self.lifetime.stands(saved.fresh_for(now));
                    }
                    return Ok(Answered::kept(saved));
                }
                Reuse::Window => {
                    self.count_reused();
                    self.reused.record(saved.observed_ms);
                    if success {
                        self.lifetime.stands(window_left(&saved, now));
                    }
                    return Ok(Answered::kept(saved));
                }
                Reuse::Ask(name, value) => {
                    request.validator = Some((name, value));
                    kept = Some(saved);
                }
                Reuse::Spent => kept = Some(saved),
            }
        }
        let response = match self.share {
            Some(share) => {
                let validator = request
                    .validator
                    .as_ref()
                    .map(|(name, value)| format!("{name}: {value}"))
                    .unwrap_or_default();
                let key = format!("{scope}\n{identity}\n{validator}");
                share
                    .requests
                    .once(key, async {
                        self.http.get(request, self.budget).await.map(Shared::from)
                    })
                    .await?
            }
            None => Shared::from(self.http.get(request, self.budget).await?),
        };
        let status = response.status;
        if status == 304
            && let Some(mut kept) = kept
        {
            let now = now_millis();
            kept.confirm(&response.headers, now);
            self.lifetime.stands(kept.fresh_for(now));
            if let Some(store) = self.answers {
                if keepable(kept.answer.status, &kept.answer.headers) {
                    store.save(&scope, &identity, kept.clone());
                } else {
                    store.forget(&scope, &identity);
                }
            }
            return Ok(Answered::kept(kept));
        }
        // A rate limit permits disclosed fallback only when the origin allows it.
        if status == 429
            && let Some(kept) = kept
            && kept.allows_stale()
        {
            // Disclose the fallback. The 429 still cost a provider request.
            self.reused.record(kept.observed_ms);
            self.lifetime.stands(None);
            return Ok(Answered::kept(kept));
        }
        if (200..300).contains(&status) {
            // An answer that states no lifetime stands as long as it is kept
            // to answer again: the window.
            let windowed = self.answers.is_some()
                && keepable(status, &response.headers)
                && window_applies(&response.headers);
            self.lifetime.stands(
                stated_lifetime(&response.headers)
                    .or_else(|| windowed.then_some(SEARCH_REUSE_WINDOW)),
            );
        }
        let Shared { headers, body, .. } = response;
        let viewed = match view {
            Some(view) if (200..300).contains(&status) => (view.decode)(body.bytes()),
            _ => None,
        };
        // What is kept: the body, or the view a read takes of it.
        let text = || match (&viewed, &body) {
            (Some(value), _) => serde_json::to_string(value).ok().map(AnswerBody::from),
            (None, _) if view.is_some() && (200..300).contains(&status) => None,
            (None, SharedBody::Text(text)) => Some(text.clone()),
            (None, SharedBody::Bytes(_)) => None,
        };
        let retry_after = retry_after(status, &headers);
        let kept_now = self.keep(&scope, &identity, status, headers, text);
        if !kept_now
            && matches!(status, 401 | 403 | 404 | 410 | 451)
            && let Some(store) = self.answers
        {
            store.forget(&scope, &identity);
        }
        Ok(Answered {
            retry_after,
            status,
            body: Body::Sent(body),
            fetched: Some((scope, identity)),
            viewed,
        })
    }

    /// Drop the answer the registry just sent for `answered` from the kept
    /// answers: its caller could not read it, so it must not answer again.
    pub(crate) fn discard(&self, answered: &Answered) {
        if let (Some(store), Some((scope, identity))) = (self.answers, answered.fetched.as_ref()) {
            store.forget(scope, identity);
        }
    }

    /// The answer kept under `scope` and `identity`, when a keeper is
    /// connected and its body fits this call.
    fn kept(&self, scope: &str, identity: &str) -> Option<SavedAnswer> {
        let saved = self.answers?.load(scope, identity)?;
        (saved.answer.body.len() <= self.budget.max_body_bytes).then_some(saved)
    }

    /// Keep an answer's `text` (its body, or the view read of it) when
    /// something can later vouch for it ([`keepable`]); a 2xx that cannot be
    /// kept, or that has no text to keep, supersedes what was kept. Whether
    /// it was kept.
    fn keep(
        &self,
        scope: &str,
        identity: &str,
        status: u16,
        headers: Vec<(String, String)>,
        text: impl FnOnce() -> Option<AnswerBody>,
    ) -> bool {
        let Some(store) = self.answers else {
            return false;
        };
        if !keepable(status, &headers) {
            if (200..300).contains(&status) {
                store.forget(scope, identity);
            }
            return false;
        }
        let Some(text) = text() else {
            store.forget(scope, identity);
            return false;
        };
        store.save(
            scope,
            identity,
            SavedAnswer {
                answer: ProviderAnswer {
                    request: identity.to_owned(),
                    status,
                    headers,
                    body: text,
                    next: None,
                    not_found: None,
                },
                observed_ms: now_millis(),
                redirected: false,
            },
        );
        true
    }

    /// A fact derived from one immutable registry resource (a crate
    /// version's archive), kept under the registry's origin and the
    /// derivation's `name`, and answered unasked ever after
    /// ([`Reuse::Pinned`]): the resource cannot change. `derive` runs on a
    /// miss only; `None` from it (the read failed) is kept nowhere.
    pub(crate) async fn derived_fact(
        &self,
        origin: &Url,
        name: &str,
        derive: impl std::future::Future<Output = Option<String>>,
    ) -> Option<String> {
        let scope = Partition::new(origin.origin().ascii_serialization(), None::<&SecretString>)
            .identity()
            .to_owned();
        let identity = format!("DERIVED {name}");
        let kept = self
            .answers
            .and_then(|store| store.load(&scope, &identity))
            .filter(|saved| saved.reuse(true, None, now_millis()) == Reuse::Pinned);
        if let Some(kept) = kept {
            return Some(kept.answer.body.as_str().to_owned());
        }
        let fact = match self.share {
            Some(share) => {
                share
                    .facts
                    .once(format!("{scope}\n{identity}"), derive)
                    .await?
            }
            None => derive.await?,
        };
        if let Some(store) = self.answers {
            store.save(
                &scope,
                &identity,
                SavedAnswer {
                    answer: ProviderAnswer {
                        request: identity.clone(),
                        status: 200,
                        headers: Vec::new(),
                        body: fact.clone().into(),
                        next: None,
                        not_found: None,
                    },
                    observed_ms: now_millis(),
                    redirected: false,
                },
            );
        }
        Some(fact)
    }

    /// Stream an archive until the selected entry is reached or the body ends.
    pub(crate) async fn stream(
        &self,
        artifact_type: ArtifactType,
        url: Url,
        sink: BodySink<'_>,
    ) -> Result<Option<()>, ArtifactError> {
        let request = ArtifactHttpRequest {
            url,
            accept: "application/octet-stream",
            authorization: None,
            dns_pin: None,
            validator: None,
        };
        let status = self.http.stream(request, self.budget, sink).await?;
        let response = ArtifactHttpResponse {
            status,
            body: Vec::new(),
            headers: Vec::new(),
        };
        Ok(response_body(artifact_type, response, true)?.map(|_| ()))
    }
}

/// Answers of one registry origin and exact credential: never another's.
fn request_scope(request: &ArtifactHttpRequest) -> String {
    Partition::new(
        request.url.origin().ascii_serialization(),
        request.authorization.as_ref(),
    )
    .identity()
    .to_owned()
}

/// The identity of a registry read: the URL and the media type asked for.
fn request_identity(request: &ArtifactHttpRequest) -> String {
    format!("GET {}\n{}", request.url, request.accept)
}

/// How long an answer GitHub's freshness rule lets stand on the lifetime
/// these `headers` state, from now ([`SavedAnswer::fresh_for`]).
fn stated_lifetime(headers: &[(String, String)]) -> Option<std::time::Duration> {
    let now = now_millis();
    SavedAnswer {
        answer: ProviderAnswer {
            request: String::new(),
            status: 200,
            headers: headers.to_vec(),
            body: String::new().into(),
            next: None,
            not_found: None,
        },
        observed_ms: now,
        redirected: false,
    }
    .fresh_for(now)
}

fn now_millis() -> u64 {
    u64::try_from(octocode_runtime_base::civil_date::unix_millis()).unwrap_or(0)
}

/// A registry response's body: `None` for a 404 when `not_found_is_empty`,
/// an error for any other non-2xx status.
pub(super) fn response_body(
    artifact_type: ArtifactType,
    response: ArtifactHttpResponse,
    not_found_is_empty: bool,
) -> Result<Option<Vec<u8>>, ArtifactError> {
    match response.status {
        200..=299 => Ok(Some(response.body)),
        404 if not_found_is_empty => Ok(None),
        status => Err(registry_error(
            artifact_type,
            status,
            &response.body,
            retry_after(status, &response.headers),
        )),
    }
}

fn retry_after(status: u16, headers: &[(String, String)]) -> Option<u32> {
    if status != 429 {
        return None;
    }
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("retry-after"))?
        .1
        .parse()
        .ok()
}

/// A registry's non-2xx answer under the status table GitHub answers share
/// ([`ProviderErrorKind::from_status`]): the same status reports the same
/// `errorCode` from every provider. The message names the registry, the
/// status, and the registry's own reason when it gives one.
fn registry_error(
    artifact_type: ArtifactType,
    status: u16,
    body: &[u8],
    retry_after_seconds: Option<u32>,
) -> ArtifactError {
    let kind = ProviderErrorKind::from_status(status);
    let registry = artifact_type::as_str(artifact_type);
    let waiting = retry_after_seconds.map(|seconds| format!(" Retry after {seconds} seconds."));
    let (summary, advice) = match kind {
        ProviderErrorKind::Authentication | ProviderErrorKind::Permission => (
            format!("{registry} denied registry access (HTTP {status})"),
            "",
        ),
        ProviderErrorKind::RateLimited => (
            format!("{registry} rate limit reached (HTTP {status})"),
            waiting.as_deref().unwrap_or(" Retry later."),
        ),
        ProviderErrorKind::NotFound => (
            format!("{registry} registry has no such resource (HTTP {status})"),
            "",
        ),
        ProviderErrorKind::Unavailable => (
            format!("{registry} registry blocked the resource for legal reasons (HTTP {status})"),
            "",
        ),
        ProviderErrorKind::Server => (
            format!("{registry} registry request failed (HTTP {status})"),
            " Retry later.",
        ),
        _ => (
            format!("{registry} registry rejected the request (HTTP {status})"),
            "",
        ),
    };
    let message = match rejection_detail(body) {
        Some(detail) => format!("{summary}: {detail}.{advice}"),
        None => format!("{summary}.{advice}"),
    };
    ArtifactError {
        retry_after_seconds,
        ..ArtifactError::new(kind.code(), message).with_status(status)
    }
}

/// The reason a JSON registry error body gives (`errors[0].detail`,
/// `error`, `message`), on one line and at most 200 chars (plus `…` when
/// truncated); registry text is data, quoted as the registry wrote it.
pub fn rejection_detail(body: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let detail = value
        .pointer("/errors/0/detail")
        .or_else(|| value.get("error"))
        .or_else(|| value.get("message"))
        .and_then(serde_json::Value::as_str)?;
    let line = detail.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = line.chars();
    let mut clipped: String = chars.by_ref().take(200).collect();
    if chars.next().is_some() {
        clipped.push('…');
    }
    (!clipped.is_empty()).then_some(clipped)
}
