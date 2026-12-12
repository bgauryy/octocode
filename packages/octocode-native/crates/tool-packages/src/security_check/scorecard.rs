//! A public repository's OpenSSF Scorecard, as deps.dev publishes it
//! (`GET /v3/projects/{projectKey}`): each check Scorecard's scan scored, with
//! the commit and Scorecard version that produced it. Heuristic signals, never
//! a verdict. A repository deps.dev holds no Scorecard for is unscored, not
//! clean; a read that failed leaves the row partial (`sourceFailed`). Only a
//! repository GitHub says is public is asked about: its name reaches a third
//! party.
use super::Net;
use super::answer::typed;
use super::repository::{RepoFacts, day};
use crate::artifact::{
    ArtifactHttpRequest, JSON, RegistryClient, RegistryLifetime, Reread, rejection_detail,
};
use octocode_contract_types::ErrorCode;
use octocode_github::ProviderErrorKind;
use serde_json::{Map, Value, json};
use url::Url;

/// The checks Scorecard runs on a GitHub repository by default: every check
/// whose documentation lists GitHub, less the experimental ones (SBOM,
/// Webhooks), as ossf/scorecard states them at
/// 4c48271472229429091d1e65621856a377c13982
/// (`docs/checks/internal/checks.yaml`, `checks/registry_test.go`). A
/// published result without one did not score it.
const GITHUB_CHECKS: [&str; 18] = [
    "Binary-Artifacts",
    "Branch-Protection",
    "CI-Tests",
    "CII-Best-Practices",
    "Code-Review",
    "Contributors",
    "Dangerous-Workflow",
    "Dependency-Update-Tool",
    "Fuzzing",
    "License",
    "Maintained",
    "Packaging",
    "Pinned-Dependencies",
    "SAST",
    "Security-Policy",
    "Signed-Releases",
    "Token-Permissions",
    "Vulnerabilities",
];

/// Scorecard's best check score (`checker.MaxResultScore`): a check scoring
/// under it found something short of the practice it checks, or, at -1,
/// could not decide.
const MAX_SCORE: i64 = 10;

/// What makes a Scorecard one scan's: the row states none without all three.
const PROVENANCE: [&str; 3] = ["score", "scoredAt", "commitSha"];

/// The wire name of this source in `sources[]`; core's `source` enum lists it.
const SOURCE: &str = "depsDev";

/// What deps.dev said of a repository's Scorecard.
#[derive(Clone, Debug)]
pub(super) enum Scorecard {
    /// The row's `scorecard` block, whole (the details view).
    Found(Value),
    /// deps.dev holds no Scorecard for the project: why, in typed values.
    NoneKnown(String),
    /// deps.dev did not answer, or not with a project this tool reads.
    Failed { code: ErrorCode, why: String },
    /// Not asked: GitHub does not say the repository is public.
    NotAsked(String),
}

/// deps.dev's key of a GitHub repository.
fn project(facts: &RepoFacts) -> String {
    format!("github.com/{}/{}", facts.owner, facts.name)
}

/// The Scorecard of the repository GitHub described as `facts`.
pub(super) async fn read(facts: &RepoFacts, net: &Net<'_>) -> Scorecard {
    let project = project(facts);
    let named = typed(&project);
    if !facts.visibility.third_party_may_hear() {
        return Scorecard::NotAsked(format!(
            "Not asked: GitHub does not say {named} is public, and a repository not known to be public is not named to a third party."
        ));
    }
    let key: String = url::form_urlencoded::byte_serialize(project.as_bytes()).collect();
    let Ok(url) = Url::parse(&format!("{}/projects/{key}", net.deps_dev_api)) else {
        return failed(
            ErrorCode::InvalidInput,
            format!(
                "deps.dev was not asked: its API base is not a URL, so the Scorecard of {named} was not read."
            ),
        );
    };
    let request = ArtifactHttpRequest {
        url,
        accept: JSON,
        authorization: None,
        dns_pin: None,
        validator: None,
    };
    // deps.dev states how long its answer stands (`max-age`): a repeat
    // within it is answered unasked, as every other kept read of the row.
    let client = RegistryClient {
        http: net.http,
        budget: net.budget,
        tags: None,
        answers: net.answers,
        reused: net.reused,
        share: Some(net.share),
        lifetime: RegistryLifetime::default(),
    };
    let response = client.answer(request, Reread::Registry, None).await;
    let unread = format!("the Scorecard of {named} was not read");
    let answer = match response {
        Err(error) => return failed(error.code, format!("deps.dev did not answer: {unread}.")),
        Ok(answer) => answer,
    };
    match answer.status {
        404 => {
            return Scorecard::NoneKnown(format!(
                "deps.dev has no project {named}, so no OpenSSF Scorecard: unscored, not clean."
            ));
        }
        200..=299 => {}
        status => {
            let mut what = format!("deps.dev did not answer (HTTP {status})");
            if let Some(detail) = rejection_detail(answer.body.bytes()) {
                what = format!("{what}, saying \"{detail}\"");
            }
            return failed(
                ProviderErrorKind::from_status(status).code(),
                format!("{what}: {unread}."),
            );
        }
    }
    let Ok(body) = serde_json::from_slice::<Value>(answer.body.bytes()) else {
        client.discard(&answer);
        return failed(
            ErrorCode::ProviderError,
            format!("deps.dev answered with a body that is not JSON: {unread}."),
        );
    };
    let Some(card) = body.get("scorecard").filter(|card| card.is_object()) else {
        return Scorecard::NoneKnown(format!(
            "deps.dev holds no OpenSSF Scorecard for {named}: unscored, not clean."
        ));
    };
    // A Scorecard is a claim about one scan: without its score, day and
    // commit it names no scan, and is not stated.
    let card = block(card);
    if PROVENANCE.iter().all(|field| card.get(field).is_some()) {
        Scorecard::Found(card)
    } else {
        failed(
            ErrorCode::ProviderError,
            format!(
                "deps.dev answered with a Scorecard missing one of {}: {unread}.",
                PROVENANCE.join(", ")
            ),
        )
    }
}

/// A read that failed with `code`, and why; one a retry may answer says so.
fn failed(code: ErrorCode, mut why: String) -> Scorecard {
    if transient(code) {
        why.push_str(" Retry later.");
    }
    Scorecard::Failed { code, why }
}

/// The row's `scorecard` block from deps.dev's: every field it states, each
/// check with its reason, details and documentation, and the checks Scorecard
/// runs on GitHub that the result lacks.
fn block(card: &Value) -> Value {
    let mut out = Map::new();
    if let Some(score) = card.get("overallScore").filter(|score| score.is_number()) {
        out.insert("score".into(), score.clone());
    }
    if let Some(date) = card.get("date").and_then(Value::as_str) {
        out.insert("scoredAt".into(), json!(day(date)));
    }
    // deps.dev names the project `github.com/<owner>/<repo>`: stated as the
    // owner and repo every other row names, so a rename shows as a difference.
    if let Some((owner, repo)) = card
        .pointer("/repository/name")
        .and_then(Value::as_str)
        .and_then(|name| name.strip_prefix("github.com/"))
        .and_then(|rest| rest.split_once('/'))
    {
        out.insert("owner".into(), json!(owner));
        out.insert("repo".into(), json!(repo));
    }
    for (field, value) in [
        ("commitSha", card.pointer("/repository/commit")),
        ("version", card.pointer("/scorecard/version")),
    ] {
        if let Some(text) = value
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
        {
            out.insert(field.into(), json!(text));
        }
    }
    let listed = card
        .get("checks")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    // Each check keyed by its name, Scorecard's own vocabulary: the key
    // every view reads a check by.
    let mut checks = listed.iter().filter_map(check).collect::<Map<_, _>>();
    let left_out = GITHUB_CHECKS
        .iter()
        .filter(|expected| !checks.contains_key(**expected))
        .collect::<Vec<_>>();
    if let Some(page) = docs_page(&mut checks) {
        out.insert("docs".into(), json!(page));
    }
    if !checks.is_empty() {
        out.insert("checks".into(), Value::Object(checks));
    }
    if !left_out.is_empty() {
        out.insert("leftOut".into(), json!(left_out));
    }
    let metadata = strings(card.get("metadata"));
    if !metadata.is_empty() {
        out.insert("metadata".into(), json!(metadata));
    }
    Value::Object(out)
}

/// One check as the row states it, by its name; a check with no name or
/// score names nothing a caller can act on.
fn check(listed: &Value) -> Option<(String, Value)> {
    let name = listed.get("name").and_then(Value::as_str)?;
    let score = listed.get("score").and_then(Value::as_i64)?;
    let mut out = json!({"score": score});
    if let Some(reason) = listed
        .get("reason")
        .and_then(Value::as_str)
        .filter(|reason| !reason.is_empty())
    {
        out["reason"] = json!(reason);
    }
    let details = strings(listed.get("details"));
    if !details.is_empty() {
        out["details"] = json!(details);
    }
    if let Some(docs) = listed
        .pointer("/documentation/url")
        .and_then(Value::as_str)
        .filter(|docs| !docs.is_empty())
    {
        out["docs"] = json!(docs);
    }
    Some((name.to_owned(), out))
}

/// The page every check's documentation is a section of: Scorecard's
/// `checks.md` at the scoring version, each check at `#<its name,
/// lowercased>`. Stated once on the block, it leaves out the `docs` of each
/// check documented there; a check documented elsewhere keeps its own.
/// `None`, each check keeping its own: a check names no page (the block's
/// page would read as one), or fewer than two checks share one.
fn docs_page(checks: &mut Map<String, Value>) -> Option<String> {
    fn section(name: &str, check: &Value) -> Option<String> {
        let docs = check.get("docs")?.as_str()?;
        let (page, anchor) = docs.rsplit_once('#')?;
        (!page.is_empty() && anchor == name.to_lowercase()).then(|| page.to_owned())
    }
    if checks.values().any(|check| check.get("docs").is_none()) {
        return None;
    }
    // The page most checks are sections of (the first such on a tie).
    let mut pages: Vec<(String, usize)> = Vec::new();
    for page in checks
        .iter()
        .filter_map(|(name, check)| section(name, check))
    {
        match pages.iter_mut().find(|(seen, _)| *seen == page) {
            Some((_, count)) => *count += 1,
            None => pages.push((page, 1)),
        }
    }
    let (page, count) = pages
        .into_iter()
        .reduce(|best, next| if next.1 > best.1 { next } else { best })?;
    if count < 2 {
        return None;
    }
    let on_page =
        |name: &str, check: &Value| section(name, check).as_deref() == Some(page.as_str());
    for (name, check) in checks.iter_mut() {
        if on_page(name, check)
            && let Some(fields) = check.as_object_mut()
        {
            fields.shift_remove("docs");
        }
    }
    Some(page)
}

/// A failure that may clear: a retry of the row may answer.
fn transient(code: ErrorCode) -> bool {
    octocode_runtime_base::id::error_codes::class(code)
        == octocode_runtime_base::id::error_codes::ErrorClass::Transient
}

fn strings(list: Option<&Value>) -> Vec<&str> {
    list.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

impl Scorecard {
    /// States the read on `data`: the `scorecard` block it found and its
    /// `sources[]` entry, read `today`. A failed read leaves the row partial
    /// and offers it again when a retry may answer.
    pub(super) fn apply(&self, data: &mut Value, today: &str) {
        let entry = match self {
            Self::Found(card) => {
                data["scorecard"] = card.clone();
                json!({"source": SOURCE, "status": "found", "observedAt": today})
            }
            Self::NoneKnown(why) => {
                json!({"source": SOURCE, "status": "noneKnown", "observedAt": today, "why": why})
            }
            Self::NotAsked(why) => json!({"source": SOURCE, "status": "notCovered", "why": why}),
            Self::Failed { code, why } => {
                json!({"source": SOURCE, "status": "failed", "errorCode": code, "why": why})
            }
        };
        match data["sources"].as_array_mut() {
            Some(sources) => sources.push(entry),
            None => data["sources"] = json!([entry]),
        }
        if let Self::Failed { code, .. } = self {
            if transient(*code) {
                data["retryable"] = json!(true);
            }
            // The entry states why; the warnings do not repeat it.
            super::source::source_failed(data, &[]);
        }
    }
}

/// What only the details view states of a Scorecard: the scan's identity
/// (the repository, commit and Scorecard version that scored it), its
/// checks' documentation page, the checks the result lacks and its metadata.
const DETAIL_FIELDS: [&str; 7] = [
    "owner",
    "repo",
    "commitSha",
    "version",
    "docs",
    "leftOut",
    "metadata",
];

/// The summary's `scorecard`: its score, the day it scored and each check
/// that failed (scored 0 to 9), as `"name": score`. Reasons, documentation,
/// inconclusive checks (-1) and [`DETAIL_FIELDS`] are the details view's,
/// one `view` value away: the same text repeats on every row of a batch.
pub(super) fn brief(card: &mut Value) {
    let Some(fields) = card.as_object_mut() else {
        return;
    };
    for detail in DETAIL_FIELDS {
        fields.shift_remove(detail);
    }
    let Some(checks) = fields.get_mut("checks").and_then(Value::as_object_mut) else {
        return;
    };
    let failing = std::mem::take(checks)
        .into_iter()
        .filter_map(|(name, check)| {
            let score = check["score"].as_i64()?;
            (0..MAX_SCORE)
                .contains(&score)
                .then(|| (name, Value::from(score)))
        })
        .collect::<Map<_, _>>();
    if failing.is_empty() {
        fields.shift_remove("checks");
    } else {
        *checks = failing;
    }
}

#[cfg(test)]
#[path = "scorecard_tests.rs"]
mod tests;
