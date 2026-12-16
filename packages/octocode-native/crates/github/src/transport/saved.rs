//! Answers kept across requests and processes, and when one may answer again.
//!
//! The origin decides. A resource named by a commit, blob or tree SHA cannot
//! change, so its answer needs no question. A `Cache-Control: max-age` is the
//! origin's own statement of how long an answer stands. Past that, a validator
//! (`ETag`, `Last-Modified`) asks whether it still stands: GitHub answers 304
//! without charging its rate limit. Only an answer with none of these and no
//! `no-cache` (a GraphQL read of a pull request) falls back to a short window
//! the caller names. A search is the one exception the caller decides whole
//! ([`SavedAnswer::search_reuse`]): GitHub states no validator for any search,
//! and `no-cache` on repository, issue and commit searches, so no origin rule
//! would ever answer a repeat; every search answers again within
//! [`super::SEARCH_REUSE_WINDOW`] instead. That reuse, and any
//! answer served because the origin rate-limited the asking, are each disclosed
//! by the time the answer was observed; reuse within the origin's own `max-age`
//! is not, since the origin stands behind it.
use reqwest::header::{HeaderName, IF_MODIFIED_SINCE, IF_NONE_MATCH};
use serde::{Deserialize, Serialize};
use std::time::{Duration, UNIX_EPOCH};

use super::ProviderAnswer;

/// An answer as it was kept.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SavedAnswer {
    pub answer: ProviderAnswer,
    /// When the origin last stood behind it (sent it or answered 304), in
    /// milliseconds since the Unix epoch.
    pub observed_ms: u64,
    /// It came through a redirect. A later request must see that redirect
    /// itself (a renamed repository is reported from it), so it always asks.
    pub redirected: bool,
}

/// Where answers are kept: a credential partition's `scope` (its
/// [`crate::Partition::identity`]) separates them, and `request` names one.
/// Everything may decline: a miss costs one more request.
pub trait SavedAnswers: Send + Sync {
    fn load(&self, scope: &str, request: &str) -> Option<SavedAnswer>;
    /// What [`Self::load`] would answer, for deciding whether it could serve
    /// ([`SavedAnswer::reuse`] reads no body): the answer, its body perhaps
    /// left out, and the body's length in bytes when the store knows it
    /// without reading it. Nothing is served from it: only a load serves,
    /// and checks the body. A body a load then finds gone or changed costs
    /// that request a question. A store that cannot tell more cheaply loads.
    fn probe(&self, scope: &str, request: &str) -> Option<(SavedAnswer, Option<usize>)> {
        self.load(scope, request).map(|saved| {
            let length = saved.answer.body.len();
            (saved, Some(length))
        })
    }
    fn save(&self, scope: &str, request: &str, saved: SavedAnswer);
    fn forget(&self, scope: &str, request: &str);
    /// The origin refused `scope`'s credential (a 401): none of the answers
    /// kept for it may serve again, pinned ones included, since a credential
    /// that no longer opens the resource gives no right to its answers.
    /// A store with nothing to retire declines.
    fn revoked(&self, _scope: &str) {}
}

/// What a saved answer can do for a request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Reuse {
    /// Answers as it is: the request names something that cannot change.
    Pinned,
    /// Answers as it is, within the lifetime the origin itself stated
    /// (`max-age`): the origin vouches for it, so nothing is disclosed.
    Fresh,
    /// Answers as it is, within the caller's window for an answer the origin
    /// neither dated nor can validate; changes since it was observed are not
    /// shown, so the reuse is disclosed.
    Window,
    /// Must be confirmed by the origin with this header first.
    Ask(HeaderName, String),
    /// Cannot answer.
    Spent,
}

impl SavedAnswer {
    /// What this answer can do for a request at `now_ms`. `pinned`: the
    /// request names an immutable resource. `window`: how long an answer
    /// without a validator or a stated lifetime may be reused.
    pub fn reuse(&self, pinned: bool, window: Option<Duration>, now_ms: u64) -> Reuse {
        let headers = &self.answer.headers;
        let age = Duration::from_millis(now_ms.saturating_sub(self.observed_ms));
        if forbids_reuse(headers) {
            return Reuse::Spent;
        }
        let lifetime = stated_lifetime(headers, self.observed_ms);
        let must_validate = has_directive(headers, "no-cache")
            || (has_directive(headers, "must-revalidate")
                && lifetime.is_none_or(|lifetime| age >= lifetime));
        if !self.redirected && !must_validate {
            if pinned {
                return Reuse::Pinned;
            }
            if lifetime.is_some_and(|lifetime| age < lifetime) {
                return Reuse::Fresh;
            }
        }
        if let Some((name, value)) = validator(headers) {
            return Reuse::Ask(name, value);
        }
        if !self.redirected
            && !must_validate
            && !has_directive(headers, "max-age")
            && window.is_some_and(|window| age < window)
        {
            return Reuse::Window;
        }
        Reuse::Spent
    }

    /// How long ago, at `now_ms`, the origin last stood behind this answer.
    #[cfg_attr(
        octocode_clippy_ratchet,
        expect(
            clippy::disallowed_methods,
            reason = "Converts the recorded receipt timestamp in Unix milliseconds, not a work limit"
        )
    )]
    fn age(&self, now_ms: u64) -> Duration {
        Duration::from_millis(now_ms.saturating_sub(self.observed_ms))
    }

    /// How much longer this answer stands, at `now_ms`, on the lifetime its
    /// origin stated (`max-age`) and nothing else; `None` when it must be
    /// asked again now ([`Reuse::Fresh`] answers it only while this is some).
    pub fn fresh_for(&self, now_ms: u64) -> Option<Duration> {
        if self.reuse(false, None, now_ms) != Reuse::Fresh {
            return None;
        }
        let age = self.age(now_ms);
        stated_lifetime(&self.answer.headers, self.observed_ms)?
            .checked_sub(age)
            .filter(|left| !left.is_zero())
    }

    /// What this search answer can do for a repeat at `now_ms`: answer as it
    /// is within `window` of being observed, whatever freshness it states
    /// (GitHub marks repository, issue and commit searches `no-cache` with no
    /// validator), disclosed as a reuse ([`Reuse::Window`]); past it, its
    /// validator asks, if it has one. An answer the origin forbids keeping
    /// (`no-store`, `Vary: *`) or that came through a redirect never answers.
    pub fn search_reuse(&self, window: Duration, now_ms: u64) -> Reuse {
        if forbids_reuse(&self.answer.headers) {
            return Reuse::Spent;
        }
        if !self.redirected && self.age(now_ms) < window {
            return Reuse::Window;
        }
        validator(&self.answer.headers)
            .map_or(Reuse::Spent, |(name, value)| Reuse::Ask(name, value))
    }

    /// The conditional header that asks the origin to confirm this answer,
    /// whatever lifetime it stated: what proves it still stands now.
    pub(super) fn revalidation(&self) -> Option<(HeaderName, String)> {
        if forbids_reuse(&self.answer.headers) {
            return None;
        }
        validator(&self.answer.headers)
    }

    /// A refused validation cannot override an origin's revalidation requirement.
    pub fn allows_stale(&self) -> bool {
        !forbids_reuse(&self.answer.headers)
            && !["no-cache", "must-revalidate"]
                .iter()
                .any(|name| has_directive(&self.answer.headers, name))
    }

    /// The origin confirmed this answer at `now_ms` with `headers` (a 304):
    /// they replace what freshness reads (RFC 9111 section 3.2); the rest of
    /// the answer stays whole.
    pub fn confirm(&mut self, headers: &[(String, String)], now_ms: u64) {
        self.observed_ms = now_ms;
        for name in [
            "cache-control",
            "date",
            "age",
            "etag",
            "last-modified",
            "vary",
        ] {
            if !headers
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case(name))
            {
                continue;
            }
            self.answer
                .headers
                .retain(|(saved_name, _)| !saved_name.eq_ignore_ascii_case(name));
            self.answer.headers.extend(
                headers
                    .iter()
                    .filter(|(key, _)| key.eq_ignore_ascii_case(name))
                    .cloned(),
            );
        }
    }
}

/// Whether a success with these `headers` is worth keeping: something can
/// later vouch for it, and the origin did not forbid keeping it.
pub fn worth_keeping(headers: &[(String, String)], pinned: bool, window: Option<Duration>) -> bool {
    !forbids_reuse(headers)
        && (!has_directive(headers, "no-cache") || validator(headers).is_some())
        && (pinned
            || window.is_some()
            || validator(headers).is_some()
            || stated_lifetime(headers, crate::budget::now_ms()).is_some())
}

/// A wildcard Vary never matches another request (RFC 9111 section 4.1).
/// A scope restriction invalidates older evidence even without organization IDs.
pub(super) fn forbids_reuse(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("x-github-sso")
            || (name.eq_ignore_ascii_case("cache-control") && no_store(value))
            || (name.eq_ignore_ascii_case("vary") && wildcard(value))
    })
}

fn wildcard(value: &str) -> bool {
    super::headers::list(value, ',').any(|member| member == "*")
}

fn no_store(value: &str) -> bool {
    super::headers::list(value, ',')
        .any(|member| directive_name(member).eq_ignore_ascii_case("no-store"))
}

impl super::ResponsePage {
    /// Consult policy headers in place, including every repeated field.
    pub(super) fn forbids_reuse(&self) -> bool {
        self.headers.contains_key("x-github-sso")
            || self
                .headers
                .get_all("cache-control")
                .iter()
                .any(|v| v.to_str().map_or(true, no_store))
            || self
                .headers
                .get_all("vary")
                .iter()
                .any(|v| v.to_str().map_or(true, wildcard))
    }
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn directives(headers: &[(String, String)]) -> impl Iterator<Item = &str> {
    headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("cache-control"))
        .flat_map(|(_, value)| super::headers::list(value, ','))
}

fn directive_name(directive: &str) -> &str {
    directive
        .split_once('=')
        .map_or(directive, |(key, _)| key)
        .trim()
}

pub(super) fn has_directive(headers: &[(String, String)], name: &str) -> bool {
    directives(headers).any(|member| directive_name(member).eq_ignore_ascii_case(name))
}

/// The `max-age` an answer states, in seconds, when it allows reuse at all.
fn stated_max_age(headers: &[(String, String)]) -> Option<u64> {
    if forbids_reuse(headers) {
        return None;
    }
    max_age(directives(headers))
}

impl super::ResponsePage {
    /// Learning a PR's lifetime needs only the response headers. A large
    /// files page need not be copied or scanned for valid UTF-8 here.
    pub(super) fn stated_max_age(&self) -> Option<u64> {
        if self.forbids_reuse() {
            return None;
        }
        max_age(
            self.headers
                .get_all("cache-control")
                .iter()
                .filter_map(|v| v.to_str().ok())
                .flat_map(|v| super::headers::list(v, ',')),
        )
    }
}

fn max_age<'a>(directives: impl Iterator<Item = &'a str>) -> Option<u64> {
    let mut lifetime = None;
    for directive in directives {
        if directive_name(directive).eq_ignore_ascii_case("no-cache") {
            return None;
        }
        let Some((name, value)) = directive.split_once('=') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("max-age") {
            let seconds =
                octocode_io::http::parse_delta_seconds(value.trim().trim_matches('"')).unwrap_or(0);
            // Conflicting freshness values are stale (RFC 9111 section 4.2.1).
            lifetime = Some(match lifetime {
                Some(previous) if previous != seconds => 0,
                _ => seconds,
            });
        }
    }
    lifetime
}

/// Freshness remaining at receipt: max-age minus the larger of apparent age
/// and upstream Age (which the transport already increased by response delay).
fn stated_lifetime(headers: &[(String, String)], observed_ms: u64) -> Option<Duration> {
    let max_age = Duration::from_secs(stated_max_age(headers)?);
    #[cfg_attr(
        octocode_clippy_ratchet,
        expect(
            clippy::disallowed_methods,
            reason = "Converts the origin's HTTP Age seconds, not a work limit"
        )
    )]
    let age = header(headers, "age")
        .and_then(octocode_io::http::parse_age)
        .map(Duration::from_secs)
        .unwrap_or_default();
    #[cfg_attr(
        octocode_clippy_ratchet,
        expect(
            clippy::disallowed_methods,
            reason = "Converts the recorded receipt timestamp in Unix milliseconds, not a work limit"
        )
    )]
    let observed = UNIX_EPOCH.checked_add(Duration::from_millis(observed_ms))?;
    let apparent_age = header(headers, "date")
        .and_then(|value| octocode_io::http::parse_http_date(value, observed))
        .and_then(|date| observed.duration_since(date).ok())
        .unwrap_or_default();
    let lifetime = max_age.saturating_sub(age.max(apparent_age));
    (!lifetime.is_zero()).then_some(lifetime)
}

fn validator(headers: &[(String, String)]) -> Option<(HeaderName, String)> {
    header(headers, "etag")
        .map(|etag| (IF_NONE_MATCH, etag.to_owned()))
        .or_else(|| {
            header(headers, "last-modified").map(|date| (IF_MODIFIED_SINCE, date.to_owned()))
        })
}

#[cfg(test)]
mod tests;
