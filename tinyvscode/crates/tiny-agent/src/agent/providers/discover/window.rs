//! Input-token limits the provider's own model catalog states, kept for this process.
//!
//! A Gemini model row carries `inputTokenLimit` (<https://ai.google.dev/api/models#Model>). A
//! catalog listing records every row's limit; a turn on a model no listing covered reads its row
//! once (`GET {base}/models/{model}`). An unanswered lookup is remembered as unknown, so it never
//! repeats every round.
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use url::Url;

use super::super::{Request, State, Wire, transport};

type Key = (String, String);

static LIMITS: LazyLock<Mutex<HashMap<Key, Option<u64>>>> = LazyLock::new(Mutex::default);

fn key(base: &Url, model: &str) -> Key {
    let model = model.strip_prefix("models/").unwrap_or(model);
    (
        base.as_str().trim_end_matches('/').to_owned(),
        model.to_owned(),
    )
}

pub(in crate::agent) fn record(base: &Url, model: &str, limit: u64) {
    if limit > 0 {
        LIMITS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key(base, model), Some(limit));
    }
}

/// The model's input-token limit from its provider catalog, or `None` when the provider does not
/// state one. `state` is the turn's, so cancelling the turn also stops a lookup in flight.
pub(in crate::agent) fn input_token_limit(request: &Request, state: &Mutex<State>) -> Option<u64> {
    let base = transport::base_url(&request.base_url).ok()?;
    let key = key(&base, &request.model);
    if let Some(known) = LIMITS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
    {
        return *known;
    }
    if !matches!(request.wire, Wire::GeminiGenerateContent) {
        return None;
    }
    let limit = fetch(&base, &key.1, request.secret.as_deref(), state);
    LIMITS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, limit);
    limit
}

fn fetch(base: &Url, model: &str, secret: Option<&str>, state: &Mutex<State>) -> Option<u64> {
    let mut url = base.clone();
    url.path_segments_mut()
        .ok()?
        .pop_if_empty()
        .push("models")
        .push(model);
    let config = transport::headers(Wire::GeminiGenerateContent, &url, secret).ok()?;
    let row = transport::exchange(&config, state).ok()?;
    row["inputTokenLimit"].as_u64().filter(|limit| *limit > 0)
}
