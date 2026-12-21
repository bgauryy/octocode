//! `POST /v1/querybatch`: many OSV queries in one request.
//!
//! OSV answers each query with record ids and `modified` stamps only, in the
//! order asked (`results[i]` answers `queries[i]`), and with `next_page_token`
//! when a query's records exceed its page. The records themselves come from
//! [`super::hydrate`].
use super::super::Net;
use super::{Ask, malformed, post};
use crate::artifact::{ArtifactError, Shared, SharedBody};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

// An id list is a search answer: OSV sends no validator or lifetime with
// `/v1/querybatch` (measured 2026-11-10), so a kept list answers a repeat of
// the same request within the disclosed search window
// ([`octocode_github::SEARCH_REUSE_WINDOW`], the window GitHub's search
// answers get) and the row states when it was observed (`observedAt`): a
// reused list is never presented as current. The records it lists are kept
// exactly, under their own `(id, modified)` ([`super::hydrate`]).

/// The most queries one `/v1/querybatch` request holds: OSV's own limit. It
/// answers 1000 and refuses 1001 with HTTP 400 `too many queries` (measured
/// 2026-11-07), so a larger batch is split here and never sent whole.
pub(super) const OSV_QUERYBATCH_MAX_QUERIES: usize = 1000;

/// A record OSV lists for a query: the key of its hydration and of the answer
/// kept for it.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(super) struct Ref {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<String>,
}

/// One page of one query to ask: the query and the token that reaches its page.
pub(super) struct PageQuery<'a> {
    pub ask: &'a Ask<'a>,
    pub token: Option<&'a str>,
}

/// What OSV lists on one page of one query.
pub(super) struct Page {
    pub refs: Vec<Ref>,
    pub next: Option<String>,
}

/// The page each query asked, in the order asked. Queries are sent in requests
/// of at most [`OSV_QUERYBATCH_MAX_QUERIES`]; a request that fails fails exactly
/// its own queries, so the pages of the others are kept.
pub(super) async fn pages(
    net: &Net<'_>,
    queries: &[PageQuery<'_>],
) -> Vec<Result<Page, ArtifactError>> {
    let mut answers = Vec::with_capacity(queries.len());
    for chunk in queries.chunks(OSV_QUERYBATCH_MAX_QUERIES) {
        answers.extend(request(net, chunk).await);
    }
    answers
}

/// What an error message calls a request's queries.
fn target(chunk: &[PageQuery<'_>]) -> String {
    match chunk {
        [only] => only.ask.target(),
        [first, rest @ ..] => format!("{} and {} more", first.ask.target(), rest.len()),
        [] => String::new(),
    }
}

async fn request(net: &Net<'_>, chunk: &[PageQuery<'_>]) -> Vec<Result<Page, ArtifactError>> {
    let target = target(chunk);
    let mut request = json!({});
    request["queries"] = Value::Array(
        chunk
            .iter()
            .map(|query| query.ask.body(query.token))
            .collect(),
    );
    let asked = Asked::new(&request);
    drop(request);
    let failed = |error: ArtifactError| chunk.iter().map(|_| Err(error.clone())).collect();
    let kept_at = list_key(net, &asked);
    let decode = |body: &[u8]| match results(body, chunk.len()) {
        Ok(results) => results
            .into_iter()
            .zip(chunk)
            .map(|(result, query)| {
                page(result).map_err(|reason| malformed(&reason, &query.ask.target()))
            })
            .collect::<Vec<_>>(),
        Err(reason) => failed(malformed(&reason, &target)),
    };
    if let Some((body, observed)) = kept_list(net, kept_at.as_ref()) {
        let pages = decode(body.as_bytes());
        if pages.iter().all(Result::is_ok) {
            super::record_hit(net, observed);
            return pages;
        }
        // Older builds saved unvalidated responses. Re-read a broken one now.
        if let (Some(store), Some((scope, key))) = (net.answers, &kept_at) {
            store.forget(scope, key);
        }
    }
    let response = match post(net, "querybatch", asked.text, &asked.digest, &target).await {
        Ok(response) => response,
        Err(error) => return failed(error),
    };
    let pages = decode(response.body.bytes());
    // The whole positional batch shares a key. Valid siblings still reach the caller.
    if pages.iter().all(Result::is_ok) {
        keep_list(net, kept_at, &response);
    }
    pages
}

/// A list request's body as sent, and its SHA-256: what both the call's
/// single flight and the kept list are keyed by, serialized and hashed once.
pub(super) struct Asked {
    text: String,
    digest: String,
}

impl Asked {
    pub(super) fn new(asked: &Value) -> Self {
        let text = asked.to_string();
        let digest = octocode_engine::digest::sha256(text.as_bytes());
        Self { text, digest }
    }
}

/// Where a list answer is kept: OSV's origin, no credential (none is sent),
/// and the exact request body.
pub(super) fn list_key(net: &Net<'_>, asked: &Asked) -> Option<(String, String)> {
    let origin = url::Url::parse(net.osv_api)
        .ok()?
        .origin()
        .ascii_serialization();
    let scope = octocode_github::Partition::new(origin, None::<&secrecy::SecretString>)
        .identity()
        .to_owned();
    Some((scope, format!("OSV querybatch {}", asked.digest)))
}

/// The list answer kept under `key` ([`list_key`]), within the search
/// window, with the observation to disclose only after a successful decode.
fn kept_list(
    net: &Net<'_>,
    key: Option<&(String, String)>,
) -> Option<(octocode_github::AnswerBody, Option<u64>)> {
    let (scope, identity) = key?;
    let saved = net.answers?.load(scope, identity)?;
    let reuse = saved.reuse(
        false,
        Some(octocode_github::SEARCH_REUSE_WINDOW),
        now_millis(),
    );
    let observed = match reuse {
        octocode_github::Reuse::Fresh => None,
        octocode_github::Reuse::Window => Some(saved.observed_ms),
        _ => return None,
    };
    Some((saved.answer.body, observed))
}

/// Keeps a list answer under `key` for a repeat of the same request
/// ([`kept_list`]).
fn keep_list(net: &Net<'_>, key: Option<(String, String)>, response: &Shared) {
    let (Some(store), Some((scope, identity))) = (net.answers, key) else {
        return;
    };
    if !octocode_github::worth_keeping(
        &response.headers,
        false,
        Some(octocode_github::SEARCH_REUSE_WINDOW),
    ) {
        store.forget(&scope, &identity);
        return;
    }
    let SharedBody::Text(text) = &response.body else {
        store.forget(&scope, &identity);
        return;
    };
    store.save(
        &scope,
        &identity,
        octocode_github::SavedAnswer {
            answer: octocode_github::ProviderAnswer {
                request: identity.clone(),
                status: response.status,
                headers: response.headers.clone(),
                body: text.clone(),
                next: None,
                not_found: None,
            },
            observed_ms: now_millis(),
            redirected: false,
        },
    );
}

fn now_millis() -> u64 {
    u64::try_from(octocode_runtime_base::civil_date::unix_millis()).unwrap_or(0)
}

/// The `results` of an answer, one for each of the `asked` queries.
fn results(body: &[u8], asked: usize) -> Result<Vec<Value>, String> {
    let value =
        serde_json::from_slice::<Value>(body).map_err(|_| "a body that is not JSON".to_owned())?;
    let Value::Object(mut fields) = value else {
        return Err("no results list".to_owned());
    };
    let Some(Value::Array(results)) = fields.remove("results") else {
        return Err("no results list".to_owned());
    };
    if results.len() != asked {
        return Err(format!("{} results for {asked} queries", results.len()));
    }
    Ok(results)
}

/// One result. `{}` is a finished, empty page; a page with no `vulns` and a
/// token is not empty, only unfinished.
fn page(result: Value) -> Result<Page, String> {
    let Value::Object(mut result) = result else {
        return Err("a result that is not an object".to_owned());
    };
    let refs = match result.remove("vulns") {
        None => Vec::new(),
        Some(Value::Array(listed)) => listed
            .into_iter()
            .map(listed_ref)
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("vulns that is not a list".to_owned()),
    };
    Ok(Page {
        refs,
        next: token_of(result.remove("next_page_token"))?,
    })
}

fn listed_ref(mut listed: Value) -> Result<Ref, String> {
    let Some(Value::String(id)) = listed.get_mut("id").map(Value::take) else {
        return Err("a listed record with no id".to_owned());
    };
    let modified = match listed.get_mut("modified").map(Value::take) {
        Some(Value::String(stamp)) => Some(stamp),
        _ => None,
    };
    Ok(Ref { id, modified })
}

fn token_of(value: Option<Value>) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(token)) if token.is_empty() => Ok(None),
        Some(Value::String(token)) => Ok(Some(token)),
        Some(_) => Err("a next_page_token that is not text".to_owned()),
    }
}
