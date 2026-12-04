//! Registry reads decode directly into the representation the caller needs.
use super::super::util::invalid;
use super::super::{ArtifactError, ReleaseTags};
use super::{ArtifactHttp, ArtifactHttpRequest, ArtifactHttpResponse, BodySink, DnsPin};
use crate::artifact::CallShare;
use crate::artifact::query::artifact_type;
use octocode_contract_types::ArtifactType;
use octocode_github::{
    Partition, ProviderAnswer, ProviderErrorKind, Reuse, SavedAnswer, SavedAnswers, worth_keeping,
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
        self.read(artifact_type, request, not_found_is_empty, |bytes| {
            serde_json::from_slice(bytes).ok()
        })
        .await
    }

    /// Decode only the selected representation, without constructing a full
    /// packument when the caller needs its version list.
    pub(crate) async fn json_view(
        &self,
        artifact_type: ArtifactType,
        url: Url,
        not_found_is_empty: bool,
        authorization: Option<SecretString>,
        dns_pin: Option<DnsPin>,
        accept: &'static str,
        view: fn(&[u8]) -> Option<serde_json::Value>,
    ) -> Result<Option<serde_json::Value>, ArtifactError> {
        let request = ArtifactHttpRequest {
            url,
            accept,
            authorization,
            dns_pin,
            validator: None,
        };
        self.read(artifact_type, request, not_found_is_empty, view)
            .await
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
        self.read(artifact_type, request, not_found_is_empty, |bytes| {
            std::str::from_utf8(bytes).ok().map(str::to_owned)
        })
        .await
    }

    async fn read<T>(
        &self,
        artifact_type: ArtifactType,
        request: ArtifactHttpRequest,
        not_found_is_empty: bool,
        decode: impl FnOnce(&[u8]) -> Option<T>,
    ) -> Result<Option<T>, ArtifactError> {
        let kept = self.kept(&request);
        let mut request = request;
        if let Some(kept) = &kept {
            match kept.reuse(false, None, now_millis()) {
                Reuse::Pinned | Reuse::Fresh | Reuse::Window => {
                    self.lifetime.stands(kept.fresh_for(now_millis()));
                    return decode(kept.answer.body.as_bytes())
                        .map(Some)
                        .ok_or_else(|| invalid(artifact_type));
                }
                Reuse::Ask(name, value) => request.validator = Some((name, value)),
                Reuse::Spent => {}
            }
        }
        let scope = request_scope(&request);
        let identity = request_identity(&request);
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
                    .once(key, self.http.get(request, self.budget))
                    .await?
            }
            None => self.http.get(request, self.budget).await?,
        };
        let status = response.status;
        if status == 304
            && let Some(mut kept) = kept
        {
            kept.confirm(&response.headers, now_millis());
            self.lifetime.stands(kept.fresh_for(now_millis()));
            let decoded = decode(kept.answer.body.as_bytes());
            if let Some(store) = self.answers {
                if worth_keeping(&kept.answer.headers, false, None) {
                    store.save(&scope, &identity, kept);
                } else {
                    store.forget(&scope, &identity);
                }
            }
            return decoded.map(Some).ok_or_else(|| invalid(artifact_type));
        }
        // A rate limit permits disclosed fallback only when the origin allows it.
        if status == 429
            && let Some(kept) = &kept
            && kept.allows_stale()
        {
            self.reused.record(kept.observed_ms);
            self.lifetime.stands(None);
            return decode(kept.answer.body.as_bytes())
                .map(Some)
                .ok_or_else(|| invalid(artifact_type));
        }
        if matches!(status, 401 | 403 | 404 | 410 | 451)
            && let Some(store) = self.answers
        {
            store.forget(&scope, &identity);
        }
        let headers = response.headers.clone();
        if (200..300).contains(&status) {
            self.lifetime.stands(stated_lifetime(&headers));
        }
        let Some(bytes) = response_body(artifact_type, response, not_found_is_empty)? else {
            return Ok(None);
        };
        let decoded = decode(&bytes).ok_or_else(|| {
            // A successful replacement supersedes the old representation even
            // when its body cannot be decoded by this caller.
            if let Some(store) = self.answers {
                store.forget(&scope, &identity);
            }
            invalid(artifact_type)
        })?;
        self.keep(status, &scope, identity, headers, bytes);
        Ok(Some(decoded))
    }

    /// The answer kept for `request`, when a keeper is connected and its
    /// body fits this call.
    fn kept(&self, request: &ArtifactHttpRequest) -> Option<SavedAnswer> {
        let saved = self
            .answers?
            .load(&request_scope(request), &request_identity(request))?;
        (saved.answer.body.len() <= self.budget.max_body_bytes).then_some(saved)
    }

    /// Keep a decoded 200 when something can later vouch for it. A body that
    /// is not text is never kept.
    fn keep(
        &self,
        status: u16,
        scope: &str,
        identity: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) {
        let Some(store) = self.answers else {
            return;
        };
        if status != 200 || !worth_keeping(&headers, false, None) {
            store.forget(scope, &identity);
            return;
        }
        let Ok(body) = String::from_utf8(body) else {
            store.forget(scope, &identity);
            return;
        };
        store.save(
            scope,
            &identity,
            SavedAnswer {
                answer: ProviderAnswer {
                    request: identity.clone(),
                    status,
                    headers,
                    body: body.into(),
                    next: None,
                    not_found: None,
                },
                observed_ms: now_millis(),
                redirected: false,
            },
        );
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
        status => Err(registry_error(artifact_type, status, &response.body)),
    }
}

/// A registry's non-2xx answer under the status table GitHub answers share
/// ([`ProviderErrorKind::from_status`]): the same status reports the same
/// `errorCode` from every provider. The message names the registry, the
/// status, and the registry's own reason when it gives one.
fn registry_error(artifact_type: ArtifactType, status: u16, body: &[u8]) -> ArtifactError {
    let kind = ProviderErrorKind::from_status(status);
    let registry = artifact_type::as_str(artifact_type);
    let (summary, advice) = match kind {
        ProviderErrorKind::Authentication | ProviderErrorKind::Permission => (
            format!("{registry} denied registry access (HTTP {status})"),
            "",
        ),
        ProviderErrorKind::RateLimited => (
            format!("{registry} rate limit reached (HTTP {status})"),
            " Retry later.",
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
    ArtifactError::new(kind.code(), message).with_status(status)
}

/// The reason a JSON registry error body gives (`errors[0].detail`,
/// `error`, `message`), on one line and at most 200 chars; registry text is
/// data, quoted as the registry wrote it.
pub fn rejection_detail(body: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let detail = value
        .pointer("/errors/0/detail")
        .or_else(|| value.get("error"))
        .or_else(|| value.get("message"))
        .and_then(serde_json::Value::as_str)?;
    let line = detail.split_whitespace().collect::<Vec<_>>().join(" ");
    let clipped = line.chars().take(200).collect::<String>();
    (!clipped.is_empty()).then_some(clipped)
}
