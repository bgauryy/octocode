//! OSV (`api.osv.dev`), this tool's source of known vulnerabilities.
//!
//! OSV's server decides what a version matches; this module never orders
//! versions. Package and commit queries go through `/v1/querybatch` (ids only,
//! [`batch`]) and each listed record is read once by `/v1/vulns/{id}`
//! ([`hydrate`]); only a record under its own `(id, modified)` is kept, since
//! OSV states no lifetime for anything else. Every request carries only what its
//! caller names, with no credential.
use super::Net;
use super::ecosystem::{self, Ecosystem, osv_name};
use super::record::{Selection, rows};
use super::source::{Confirmed, Source, SourceResult, Target};
use crate::artifact::{
    ArtifactError, ArtifactHttpRequest, JSON, Shared, SharedBody, rejection_detail,
};
use octocode_contract_types::ErrorCode;
use octocode_github::ProviderErrorKind;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use url::Url;

/// OSV requests one call has in flight at once, every row of it together
/// ([`crate::artifact::CallShare`]): how politely a call asks the public API,
/// not a limit on how many it reads.
pub(super) const CONCURRENT_READS: usize = 8;

/// Count only a validated answer that avoided a provider request. A window
/// hit also needs its observation disclosed, unlike a fresh or pinned answer.
fn record_hit(net: &Net<'_>, observed: Option<u64>) {
    if let Some(stats) = net.budget.stats() {
        stats.count_reused();
    }
    if let Some(observed) = observed {
        net.reused.record(observed);
    }
}

/// What one OSV query asks about.
enum Ask<'a> {
    Package {
        ecosystem: Ecosystem,
        release: Option<&'a str>,
        name: &'a str,
        version: Option<&'a str>,
        /// The Go package path inside `name`, when `name` is its module.
        import: Option<&'a str>,
        /// OSV cannot order this ecosystem's versions: it is asked by name and
        /// `version` is compared here against each record's ranges.
        by_name: bool,
    },
    Commit(&'a str),
}

impl Ask<'_> {
    /// The Go package path the records are narrowed to.
    fn import(&self) -> Option<String> {
        match self {
            Self::Package { import, .. } => import.map(str::to_owned),
            Self::Commit(_) => None,
        }
    }

    /// The version compared here, when OSV cannot order the ecosystem's.
    fn compared(&self) -> Option<&str> {
        match self {
            Self::Package {
                by_name: true,
                version,
                ..
            } => *version,
            _ => None,
        }
    }

    /// As a message states it.
    fn target(&self) -> String {
        match self {
            Self::Package {
                name,
                version: Some(version),
                ..
            } => format!("{name}@{version}"),
            Self::Package { name, .. } => (*name).to_owned(),
            Self::Commit(commit) => format!("commit {commit}"),
        }
    }

    /// The whole query: nothing but the package and version, or the commit
    /// alone (OSV refuses a version beside it), and the page token.
    fn body(&self, token: Option<&str>) -> Value {
        let mut body = match self {
            Self::Package {
                ecosystem,
                release,
                name,
                version,
                by_name,
                ..
            } => {
                let mut body =
                    json!({"package": {"name": name, "ecosystem": osv_name(*ecosystem, *release)}});
                if let Some(version) = version.filter(|_| !by_name) {
                    body["version"] = json!(version);
                }
                body
            }
            Self::Commit(commit) => json!({"commit": commit}),
        };
        if let Some(token) = token {
            body["page_token"] = json!(token);
        }
        body
    }
}

/// What OSV knows about a target.
pub(super) async fn ask(target: &Target, net: &Net<'_>) -> Result<SourceResult, ArtifactError> {
    match target {
        Target::Package(confirmed) => {
            let names =
                super::repository_name::filed_under(&confirmed.name, confirmed.path.as_deref());
            let by_name = !ecosystem::osv_orders_versions(confirmed.ecosystem)?;
            let asks = names
                .iter()
                .map(|name| Ask::Package {
                    ecosystem: confirmed.ecosystem,
                    release: confirmed.release.as_deref(),
                    name,
                    version: confirmed.version.as_deref(),
                    import: confirmed.import.as_deref(),
                    by_name,
                })
                .collect::<Vec<_>>();
            walk(
                net,
                &asks,
                &Selection::Named(confirmed.ecosystem, &names, confirmed.release.as_deref()),
                confirmed.resume.as_deref(),
            )
            .await
        }
        Target::Commit { commit, resume } => {
            walk(
                net,
                &[Ask::Commit(commit)],
                &Selection::All,
                resume.as_deref(),
            )
            .await
        }
        Target::Advisory(id) => check_advisory(net, id).await,
    }
}

/// Every page of the first query from `start` until no token follows, and every
/// record it lists, with what the others (the same target under its other
/// names) list besides. A page with no `vulns` and a token is not empty: only the end of
/// the walk says so. A later page or record lost to time or a transient failure
/// saves what was read with the state that reaches the rest, so the row lists
/// its advisories once the walk finished or not at all; anything else fails
/// whole, so a record is never dropped and a failure never reads as clean.
async fn walk(
    net: &Net<'_>,
    asks: &[Ask<'_>],
    selection: &Selection<'_>,
    start: Option<&str>,
) -> Result<SourceResult, ArtifactError> {
    let Some(ask) = asks.first() else {
        return Err(malformed("no query", "a target with no name"));
    };
    let target = ask.target();
    let starts = asks
        .iter()
        .enumerate()
        .map(|(index, ask)| walk::Start {
            ask,
            resume: start.filter(|_| index == 0),
        })
        .collect::<Vec<_>>();
    let mut walks = walk::walk_all(net, &starts).await.into_iter();
    let mut walked = walks
        .next()
        .unwrap_or_else(|| Err(malformed("no answer", &target)))?;
    if let Some(stopped) = walked.stopped {
        return Ok(SourceResult::new(Source::Osv).stopped(stopped.saved, stopped.reason));
    }
    for other in walks {
        let other = other?;
        // Its saved state has no place in the row's one walk: not read whole,
        // it is OSV not answering, never a name with no advisory.
        if let Some(stopped) = other.stopped {
            return Err(ArtifactError::new(ErrorCode::ProviderError, stopped.reason));
        }
        for record in other.read {
            let Some(known) = walked
                .read
                .iter_mut()
                .find(|known| known["id"] == record["id"])
            else {
                walked.read.push(record);
                continue;
            };
            // A resumed walk can predate the record an alias just read.
            // Only a strictly newer instant supersedes it, in its original slot.
            if !std::sync::Arc::ptr_eq(known, &record)
                && let (Some(old), Some(new)) = (modified(known), modified(&record))
                && new > old
            {
                *known = record;
            }
        }
    }
    let mut result = SourceResult::new(Source::Osv);
    // Alias walks have merged. Take ownership of each unique record without
    // copying its JSON, preserving any intentional repeats within one walk.
    let records = walked
        .read
        .into_iter()
        .map(std::sync::Arc::unwrap_or_clone)
        .collect();
    let (kept, apart) = imports::split(records, walked.import.as_deref(), selection);
    let kept = match ask.compared() {
        Some(version) => {
            let narrowed = versions::narrow(kept, selection, version);
            result.compared_here = true;
            result.unmatched = narrowed.unmatched;
            narrowed.kept
        }
        None => kept,
    };
    result.advisories = rows(&kept, selection, &target)?;
    result.module_only = rows(&apart, selection, &target)?;
    Ok(result)
}

fn modified(record: &Value) -> Option<(i64, u32)> {
    octocode_runtime_base::civil_date::parse_rfc3339(record.get("modified")?.as_str()?)
}

/// Whether OSV lists the package in the release at all, whatever the version.
/// OSV answers a version of a release it does not name, and one no advisory
/// covers, with the same nothing; any record of the package in that release
/// says it names the release. A package with no version asked is already asked by name.
pub(super) async fn names_release(
    confirmed: &Confirmed,
    net: &Net<'_>,
) -> Result<bool, ArtifactError> {
    let ask = Ask::Package {
        ecosystem: confirmed.ecosystem,
        release: confirmed.release.as_deref(),
        name: &confirmed.name,
        version: None,
        import: None,
        by_name: false,
    };
    let target = ask.target();
    let mut seen = BTreeSet::new();
    let mut token: Option<String> = None;
    loop {
        let query = batch::PageQuery {
            ask: &ask,
            token: token.as_deref(),
        };
        let page = batch::pages(net, &[query])
            .await
            .pop()
            .unwrap_or_else(|| Err(malformed("no answer", &target)))?;
        if !page.refs.is_empty() {
            return Ok(true);
        }
        let Some(next) = page.next else {
            return Ok(false);
        };
        if !seen.insert(next.clone()) {
            return Err(malformed("the same page token twice", &target));
        }
        token = Some(next);
    }
}

/// The id of every record OSV keeps for the package in the release, whatever
/// the version: the pages of one query by name. What tells whether OSV keeps a
/// record of the package, for each of many ids, without reading each one.
pub(super) async fn record_ids(
    confirmed: &Confirmed,
    net: &Net<'_>,
) -> Result<BTreeSet<String>, ArtifactError> {
    let ask = Ask::Package {
        ecosystem: confirmed.ecosystem,
        release: confirmed.release.as_deref(),
        name: &confirmed.name,
        version: None,
        import: None,
        by_name: false,
    };
    let target = ask.target();
    let mut ids = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut token: Option<String> = None;
    loop {
        let query = batch::PageQuery {
            ask: &ask,
            token: token.as_deref(),
        };
        let page = batch::pages(net, &[query])
            .await
            .pop()
            .unwrap_or_else(|| Err(malformed("no answer", &target)))?;
        ids.extend(page.refs.into_iter().map(|listed| listed.id));
        let Some(next) = page.next else {
            return Ok(ids);
        };
        if !seen.insert(next.clone()) {
            return Err(malformed("the same page token twice", &target));
        }
        token = Some(next);
    }
}

/// One record by id, withdrawn ones included. An id OSV does not have is not
/// found, never clean. A record read by id names no stamp to ask by, so it
/// is kept as a search answer: a repeat within the search window reads the
/// kept one, and the row states when it was observed ([`hydrate::by_id_kept`]).
async fn check_advisory(net: &Net<'_>, id: &str) -> Result<SourceResult, ArtifactError> {
    let record = match hydrate::by_id_kept(net, id) {
        Some(record) => record,
        None => {
            let Some(fetched) = by_id(net, id).await? else {
                return Err(ArtifactError::new(
                    ErrorCode::NotFound,
                    format!(
                        "OSV has no record {id}: this says nothing about whether it exists elsewhere."
                    ),
                )
                .with_status(404));
            };
            hydrate::keep_by_id(net, id, &fetched);
            fetched.record
        }
    };
    let mut result = SourceResult::new(Source::Osv);
    result.advisories = rows(&[record], &Selection::All, id)?;
    Ok(result)
}

/// Whether the rest of a walk stays reachable after `error`: time ran out, or
/// OSV failed in a way a later call may not. A rejected request or a cancelled
/// call does not resume.
fn can_resume(error: &ArtifactError) -> bool {
    if error.retryable == Some(false) {
        return false;
    }
    match (error.code, error.status) {
        (ErrorCode::Cancelled, _) => false,
        (_, Some(status)) => octocode_io::retry::classify_status(status).is_retryable(),
        (_, None) => {
            use octocode_runtime_base::id::error_codes::{ErrorClass, class};
            answered_unreadably(error) || class(error.code) == ErrorClass::Transient
        }
    }
}

fn request(net: &Net<'_>, path: &str) -> Result<ArtifactHttpRequest, ArtifactError> {
    let url = Url::parse(&format!("{}/{path}", net.osv_api))
        .map_err(|_| ArtifactError::new(ErrorCode::InvalidInput, "Invalid OSV request."))?;
    Ok(ArtifactHttpRequest {
        url,
        accept: JSON,
        authorization: None,
        dns_pin: None,
        validator: None,
    })
}

/// The shared transport names its usual peer, a registry.
fn transport_failure(mut error: ArtifactError, target: &str) -> ArtifactError {
    let what = error.message.replacen("Artifact registry", "OSV", 1);
    error.message = format!(
        "{}: advisories for {target} were not checked.",
        what.trim_end_matches('.')
    );
    error
}

/// Keep the reason and the retry offer in sync with OSV pagination. A
/// different failed source may already have made the row retryable.
pub(super) fn record_failure(data: &mut Value, error: &ArtifactError, context: &str) {
    let mut why = format!("{}{context}.", unread_reason(error));
    if can_resume(error) {
        why.push_str(" Retry later.");
        data["retryable"] = json!(true);
    }
    let entry = json!({"source": "osv", "status": "failed", "errorCode": error.code, "why": why});
    match data["sources"].as_array_mut() {
        Some(sources) => sources.insert(0, entry),
        None => data["sources"] = json!([entry]),
    }
    super::source::source_failed(data, &[]);
}

/// Why OSV did not answer, from the failure's code and HTTP status only: an
/// error's message can hold the id asked and OSV's own text, and a sentence
/// built from source data states neither.
pub(super) fn unread_reason(error: &ArtifactError) -> String {
    let code = serde_json::to_value(error.code)
        .ok()
        .and_then(|code| code.as_str().map(str::to_owned))
        .unwrap_or_default();
    match error.status {
        Some(status) => format!("OSV did not answer: HTTP {status}, {code}"),
        None if answered_unreadably(error) => {
            format!("OSV answered, but not with records this tool could read: {code}")
        }
        None => format!("OSV did not answer: {code}"),
    }
}

/// How [`malformed`] opens its message: OSV answered, with what this tool
/// could not read.
const ANSWERED_WITH: &str = "OSV answered with ";

/// OSV answered, but not with records this tool could read ([`malformed`]),
/// unlike an answer that never came.
pub(super) fn answered_unreadably(error: &ArtifactError) -> bool {
    error.status.is_none() && error.message.starts_with(ANSWERED_WITH)
}

/// A non-2xx answer under the status table GitHub answers share; the message
/// names OSV, not a registry.
fn status_failure(status: u16, body: &[u8], target: &str) -> ArtifactError {
    let mut what = format!("OSV did not answer (HTTP {status})");
    if let Some(detail) = rejection_detail(body) {
        what = format!("{what}, saying \"{detail}\"");
    }
    let mut message = format!("{what}: advisories for {target} were not checked.");
    if octocode_io::retry::classify_status(status).is_retryable() {
        message.push_str(" Retry later.");
    }
    ArtifactError::new(ProviderErrorKind::from_status(status).code(), message).with_status(status)
}

pub(super) fn malformed(reason: &str, target: &str) -> ArtifactError {
    ArtifactError::new(
        ErrorCode::ProviderError,
        format!("{ANSWERED_WITH}{reason}: advisories for {target} were not checked. Retry later."),
    )
}

/// A POST of `body` (its SHA-256 `digest`), sent once in the call however
/// many rows send it, under the call's bound on OSV requests in flight.
async fn post(
    net: &Net<'_>,
    path: &str,
    body: String,
    digest: &str,
    target: &str,
) -> Result<Shared, ArtifactError> {
    let request = request(net, path)?;
    let key = format!("POST {}\n{digest}", request.url);
    let response = net
        .share
        .requests
        .once(key, async move {
            let _permit = net.share.advisory_permit(CONCURRENT_READS).await;
            net.http
                .post(request, body.into_bytes(), net.budget)
                .await
                .map(Shared::from)
        })
        .await
        .map_err(|error| transport_failure(error, target))?;
    if (200..300).contains(&response.status) {
        return Ok(response);
    }
    Err(status_failure(
        response.status,
        response.body.bytes(),
        target,
    ))
}

/// A decoded record with the origin policy that accompanied that exact body.
/// Internal callers return the record value; hydration also needs its policy,
/// and keeps the body it was read from ([`FetchedRecord::text`]).
pub(super) struct FetchedRecord {
    pub(super) record: Value,
    pub(super) status: u16,
    pub(super) headers: Vec<(String, String)>,
    /// The text OSV sent: a JSON record, so always text.
    pub(super) text: octocode_github::AnswerBody,
}

/// One record by id, withdrawn ones included; `None` when OSV has no such id.
/// Read once in a call, whichever of its rows asks, under the call's bound on
/// OSV requests in flight.
pub(super) async fn by_id(net: &Net<'_>, id: &str) -> Result<Option<FetchedRecord>, ArtifactError> {
    let encoded: String = url::form_urlencoded::byte_serialize(id.as_bytes()).collect();
    let request = request(net, &format!("vulns/{encoded}"))?;
    let key = format!("GET {}", request.url);
    let response = net
        .share
        .requests
        .once(key, async move {
            let _permit = net.share.advisory_permit(CONCURRENT_READS).await;
            net.http.get(request, net.budget).await.map(Shared::from)
        })
        .await
        .map_err(|error| transport_failure(error, id))?;
    match response.status {
        200..=299 => {
            let not_json = || malformed("a body that is not JSON", id);
            let SharedBody::Text(text) = response.body else {
                return Err(not_json());
            };
            let record = serde_json::from_slice(text.as_bytes()).map_err(|_| not_json())?;
            Ok(Some(FetchedRecord {
                record,
                status: response.status,
                headers: response.headers,
                text,
            }))
        }
        404 => Ok(None),
        status => Err(status_failure(status, response.body.bytes(), id)),
    }
}

mod batch;
mod hydrate;
mod imports;
mod versions;
mod walk;

pub(super) use versions::{is_whole_tag, whole, written_ranges_clear};

#[cfg(test)]
mod tests;

#[test]
fn cancelled_osv_does_not_offer_a_retry_or_erase_another_sources_retry() {
    let cancelled = ArtifactError::new(ErrorCode::Cancelled, "cancelled");
    for mut row in [json!({}), json!({"retryable":true})] {
        let prior = row["retryable"].clone();
        record_failure(&mut row, &cancelled, "");
        assert_eq!(row["retryable"], prior);
        assert!(!row["sources"][0]["why"].to_string().contains("Retry"));
    }
}
