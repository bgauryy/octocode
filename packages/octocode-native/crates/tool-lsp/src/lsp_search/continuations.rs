//! Provider evidence retained only for explicitly emitted LSP continuations.
//!
//! Answers are retained as the output gate leaves them
//! ([`ContentSecurity::seal_output`]): a later page renders from them and
//! passes the same gate, a fixed point, so its rows equal a whole pass while
//! no credential a server returned (hover text, symbol details) reaches the
//! store. Data a later page sends back to the server (hierarchy items,
//! opaque `data`, URIs) must stay byte-exact: where the gate rewrites it
//! (a JDT handle spells `key="L…"`), the store keeps the gated bytes and
//! the server's own bytes stay in this process only ([`Held`]), so a page
//! read after a restart restarts instead of sending the server a rewritten
//! item. No continuation is refused for it.
//!
//! A page's gated answers are one blob stored under its content digest, once
//! however many continuations (and later pages) read it; each continuation
//! stores only its query and the blob's digest. A later page that recorded
//! nothing new since its open names the blob it opened: no second gate pass,
//! no write.
use super::{LspFailure, lsp_search_query};
use octocode_contract_types::{ErrorCode, LspSearchQuery};
use octocode_lsp::client::{ProviderAnswers, ResponseScope};
use octocode_runtime_base::cache::{CacheConfig, CacheKey, CompressedCodec, Store};
use octocode_runtime_base::security::ContentSecurity;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Serialize, Deserialize)]
struct Selected {
    query: LspSearchQuery,
    revision: String,
    /// The content digest of the answers blob the page reads
    /// ([`Stored::Answers`]): the gated answers and the server bytes held
    /// for them, so two answers that gate alike but differ in held bytes are
    /// two blobs.
    answers: String,
    /// JSON pointers (into `answers`) of the protocol values the gate
    /// rewrote: `answers` holds them gated; their server bytes are [`Held`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    held: Vec<String>,
}

/// What the continuation store keeps: a continuation's selection, or the
/// answers blob selections name by digest.
#[derive(Clone, Serialize, Deserialize)]
enum Stored {
    Page(Box<Selected>),
    Answers(ProviderAnswers),
}

/// The server's bytes of the protocol values a [`Selected`] holds gated,
/// by pointer, in this process only: they go back to the server and are
/// never shown, and no store writes them.
type Held = Vec<(String, Value)>;

/// What [`ContinuationAnswers::open`] restored: the answers the page starts
/// from (shared with its scope), and the blob and held pointers they came
/// from, which [`ContinuationAnswers::retain`] names again when the page
/// recorded nothing new.
pub(super) struct Opened {
    answers: ProviderAnswers,
    blob: String,
    held: Vec<String>,
}

pub struct ContinuationAnswers {
    store: Store<Stored, CompressedCodec>,
    /// Always in memory, whatever the storage mode; by answers blob.
    held: Store<Held>,
    policy: String,
}

fn failure(code: ErrorCode, message: &str) -> LspFailure {
    LspFailure {
        code,
        message: message.into(),
        retryable: false,
        lexical_fallback: false,
    }
}
fn pinned(query: &LspSearchQuery) -> bool {
    // Snapshot is contract-private progress, shared by location, importer,
    // and hierarchy-candidate continuations. Public fresh rows carry none.
    lsp_search_query::snapshot(query).is_some()
}
fn with_snapshot(query: &LspSearchQuery, snapshot: &str) -> Result<LspSearchQuery, LspFailure> {
    let mut row = lsp_search_query::to_row(query);
    row["snapshot"] = Value::String(snapshot.into());
    serde_json::from_value(row).map_err(|_| {
        failure(
            ErrorCode::RequestFailed,
            "The saved LSP continuation could not be represented.",
        )
    })
}

impl ContinuationAnswers {
    pub fn new(config: CacheConfig, disk: Option<PathBuf>, policy: String) -> Self {
        Self {
            store: Store::new(config.clone(), disk),
            held: Store::new(config, None),
            policy,
        }
    }
    pub fn clear_memory(&self) {
        self.store.clear_memory();
        self.held.clear_memory();
    }
    fn key(&self, snapshot: &str) -> CacheKey {
        CacheKey {
            namespace: "lsp-selected-answers-v2".into(),
            scope: self.policy.clone(),
            resource: snapshot.into(),
        }
    }
    fn blob_key(&self, blob: &str) -> CacheKey {
        CacheKey {
            namespace: "lsp-answers-blob-v1".into(),
            scope: self.policy.clone(),
            resource: blob.into(),
        }
    }
    pub(super) fn open(
        &self,
        query: LspSearchQuery,
    ) -> Result<(LspSearchQuery, ResponseScope, Option<Opened>), LspFailure> {
        if !pinned(&query) {
            return Ok((query, ResponseScope::default(), None));
        }
        let expired = || {
            failure(
                ErrorCode::ResponseSnapshotExpired,
                "The selected LSP provider answer is no longer retained. Restart the original request without its cursor.",
            )
        };
        let snapshot = lsp_search_query::snapshot(&query).unwrap_or_default();
        let page = self
            .store
            .get(&self.key(snapshot))
            .ok_or_else(expired)?
            .value;
        let Stored::Page(saved) = &*page else {
            return Err(expired());
        };
        let expected = with_snapshot(&saved.query, snapshot)?;
        if lsp_search_query::to_row(&expected) != lsp_search_query::to_row(&query) {
            return Err(failure(
                ErrorCode::InvalidInput,
                "The LSP continuation does not match its issued query.",
            ));
        }
        let blob_key = self.blob_key(&saved.answers);
        let blob = self.store.get(&blob_key).ok_or_else(expired)?.value;
        let Stored::Answers(gated) = &*blob else {
            return Err(expired());
        };
        let answers = if saved.held.is_empty() {
            gated.clone()
        } else {
            let held = self.held.get(&blob_key).ok_or_else(|| failure(ErrorCode::ResponseSnapshotExpired,
                "The selected LSP provider answer is no longer retained in this process. Restart the original request without its cursor."))?.value;
            restore(gated, &held)?
        };
        let opened = Opened {
            answers: answers.clone(),
            blob: saved.answers.clone(),
            held: saved.held.clone(),
        };
        Ok((
            saved.query.clone(),
            ResponseScope {
                generation: saved.revision.clone(),
                answers: Some(Arc::new(Mutex::new(answers))),
                ..Default::default()
            },
            Some(opened),
        ))
    }
    pub(super) fn retain(
        &self,
        row: &mut Value,
        scope: &ResponseScope,
        opened: Option<&Opened>,
        deadline: std::time::Instant,
    ) -> Result<(), LspFailure> {
        if row.get("status").and_then(Value::as_str) == Some("error") {
            return Ok(());
        }
        let Some(answers) = &scope.answers else {
            return Ok(());
        };
        in_output(row, |output| {
            let paths = continuation_paths(output)?;
            if paths.is_empty() {
                return Ok(());
            }
            let answers = answers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let blob = self.stored_blob(&answers, opened, deadline)?;
            for path in paths {
                if let Some(call) = output.pointer_mut(&path) {
                    self.retain_call(call, &scope.generation, &blob, deadline)?;
                }
            }
            Ok(())
        })
    }

    /// The digest of the stored answers blob of `answers`, and the pointers
    /// of the values it holds gated: the blob `opened` came from when the
    /// page recorded nothing new and the blob is still retained; else
    /// `answers` through the output gate, stored once under its digest.
    fn stored_blob(
        &self,
        answers: &ProviderAnswers,
        opened: Option<&Opened>,
        deadline: std::time::Instant,
    ) -> Result<(String, Vec<String>), LspFailure> {
        if let Some(opened) = opened
            && answers.same_as(&opened.answers)
        {
            let key = self.blob_key(&opened.blob);
            if self.store.refresh(&key) && (opened.held.is_empty() || self.held.refresh(&key)) {
                return Ok((opened.blob.clone(), opened.held.clone()));
            }
        }
        let (gated, held) = sealed(answers)?;
        let blob = octocode_runtime_base::digest::json_sha256(
            &serde_json::to_value((&gated, &held)).map_err(|_| encode_failure())?,
        );
        let key = self.blob_key(&blob);
        let mut retained = true;
        if !held.is_empty() && !self.held.refresh(&key) {
            let held_bytes = octocode_engine::json_size::bytes(&held).unwrap_or(usize::MAX);
            retained = self
                .held
                .put_until(
                    deadline,
                    key.clone(),
                    held.clone(),
                    held_bytes,
                    octocode_runtime_base::cache::CONTINUATION_RETENTION,
                )
                .1;
        }
        if retained && !self.store.refresh(&key) {
            let bytes = octocode_engine::json_size::bytes(&gated).unwrap_or(usize::MAX);
            retained = self
                .store
                .put_until(
                    deadline,
                    key,
                    Stored::Answers(gated),
                    bytes,
                    octocode_runtime_base::cache::CONTINUATION_RETENTION,
                )
                .1;
        }
        if !retained {
            return Err(not_retained());
        }
        Ok((blob, held.into_iter().map(|(pointer, _)| pointer).collect()))
    }

    fn retain_call(
        &self,
        value: &mut Value,
        revision: &str,
        (blob, held): &(String, Vec<String>),
        deadline: std::time::Instant,
    ) -> Result<(), LspFailure> {
        if value.get("tool").and_then(Value::as_str)
            == Some(octocode_runtime_base::id::ToolId::LspSearch.as_str())
            && let Some(queries) = value
                .pointer_mut("/input/queries")
                .and_then(Value::as_array_mut)
        {
            for query in queries {
                let parsed =
                    serde_json::from_value::<LspSearchQuery>(query.clone()).map_err(|_| {
                        failure(
                            ErrorCode::RequestFailed,
                            "A declared LSP continuation has an invalid saved query.",
                        )
                    })?;
                if !pinned(&parsed) {
                    continue;
                }
                let selected = Selected {
                    query: parsed,
                    revision: revision.into(),
                    answers: blob.clone(),
                    held: held.clone(),
                };
                // The blob's digest names the answers and their held bytes.
                let snapshot = octocode_runtime_base::digest::json_sha256(
                    &serde_json::to_value(&selected).map_err(|_| encode_failure())?,
                );
                let bytes = octocode_engine::json_size::bytes(&selected).unwrap_or(usize::MAX);
                let retained = self
                    .store
                    .put_until(
                        deadline,
                        self.key(&snapshot),
                        Stored::Page(Box::new(selected)),
                        bytes,
                        octocode_runtime_base::cache::CONTINUATION_RETENTION,
                    )
                    .1;
                if !retained {
                    return Err(not_retained());
                }
                query["snapshot"] = Value::String(snapshot);
            }
            return Ok(());
        }
        Ok(())
    }
}

/// JSON pointers to the lspSearch continuations `output` (a `results`
/// envelope) declares.
fn continuation_paths(output: &Value) -> Result<Vec<String>, LspFailure> {
    let mut paths = Vec::new();
    octocode_runtime_base::response::continuations::visit_calls(
        octocode_runtime_base::id::ToolId::LspSearch,
        output,
        &mut |call, path| {
            if call["kind"] == "continue"
                && call["tool"] == octocode_runtime_base::id::ToolId::LspSearch.as_str()
            {
                paths.push(octocode_runtime_base::json_pointer::of(path));
            }
        },
    )
    .map_err(|_| {
        failure(
            ErrorCode::RequestFailed,
            "Could not inspect declared LSP continuations.",
        )
    })?;
    Ok(paths)
}

/// Whether `row` declares an lspSearch continuation, which
/// [`ContinuationAnswers::retain`] pins to the page's revision.
pub(super) fn declares_continuation(row: &mut Value) -> Result<bool, LspFailure> {
    in_output(row, |output| Ok(!continuation_paths(output)?.is_empty()))
}

/// `visit` of `row` as the one result of a tool output (the `results`
/// envelope the output schema describes); `row` is back in place after,
/// whatever `visit` returns.
fn in_output<T>(row: &mut Value, visit: impl FnOnce(&mut Value) -> T) -> T {
    let mut output = serde_json::json!({"results": [{"index": 0, "data": std::mem::take(row)}]});
    let visited = visit(&mut output);
    *row = output["results"][0]["data"].take();
    visited
}

fn not_retained() -> LspFailure {
    failure(
        ErrorCode::RequestFailed,
        "The selected LSP evidence could not be retained; no continuation was issued. Restart the original request.",
    )
}

fn encode_failure() -> LspFailure {
    failure(
        ErrorCode::RequestFailed,
        "Could not encode selected LSP evidence.",
    )
}

/// `answers` through the output gate, with the server's bytes of each
/// protocol value the gate rewrote (see [`protocol_rewrites`]). A gate that
/// changed the answer's shape (a key) leaves nothing to restore by pointer:
/// no continuation is issued.
fn sealed(answers: &ProviderAnswers) -> Result<(ProviderAnswers, Held), LspFailure> {
    let raw = serde_json::to_value(answers).map_err(|_| encode_failure())?;
    let clean = ContentSecurity::new()
        .seal_output(raw.clone(), false, || Ok::<_, std::convert::Infallible>(()))
        .unwrap_or_else(|never| match never {})
        .into_value();
    if raw == clean {
        return Ok((answers.clone(), Held::new()));
    }
    let mut held = Held::new();
    if !protocol_rewrites(&raw, &clean, false, &mut String::new(), &mut held) {
        return Err(failure(
            ErrorCode::ContentSecurityLimit,
            "The output gate changed the shape of the language server's answer, so it cannot be retained and no continuation was issued. Request a narrower answer (a smaller line window, another anchor or operation) that fits one page.",
        ));
    }
    let clean = serde_json::from_value(clean).map_err(|_| encode_failure())?;
    Ok((clean, held))
}

/// `answers` with each held pointer set back to the server's bytes.
fn restore(answers: &ProviderAnswers, held: &Held) -> Result<ProviderAnswers, LspFailure> {
    let mut value = serde_json::to_value(answers).map_err(|_| encode_failure())?;
    for (pointer, raw) in held {
        *value.pointer_mut(pointer).ok_or_else(encode_failure)? = raw.clone();
    }
    serde_json::from_value(value).map_err(|_| encode_failure())
}

/// Collect into `held`, by JSON pointer, the server's bytes of every value
/// the gate rewrote inside a URI, opaque `data`, or a hierarchy item (an
/// object with `uri` and `selectionRange`, which incoming/outgoing and
/// super/subtype requests send back whole). `false` when `clean` differs
/// from `raw` in shape: an object key or an array length.
fn protocol_rewrites(
    raw: &Value,
    clean: &Value,
    protocol: bool,
    pointer: &mut String,
    held: &mut Held,
) -> bool {
    match (raw, clean) {
        (Value::Object(raw), Value::Object(clean)) => {
            if raw.len() != clean.len() || raw.keys().any(|key| !clean.contains_key(key)) {
                return false;
            }
            let item = protocol || (raw.contains_key("uri") && raw.contains_key("selectionRange"));
            raw.iter().all(|(key, value)| {
                let protocol = item || matches!(key.as_str(), "data" | "uri" | "targetUri");
                let at = pointer.len();
                pointer.push('/');
                pointer.push_str(&octocode_runtime_base::json_pointer::escape(key));
                let same_shape = protocol_rewrites(value, &clean[key], protocol, pointer, held);
                #[cfg_attr(
                    octocode_clippy_ratchet,
                    expect(
                        clippy::disallowed_methods,
                        reason = "Restore the parent JSON pointer after visiting a child; retained evidence was cloned into held"
                    )
                )]
                {
                    pointer.truncate(at);
                }
                same_shape
            })
        }
        (Value::Array(raw), Value::Array(clean)) => {
            raw.len() == clean.len()
                && raw
                    .iter()
                    .zip(clean)
                    .enumerate()
                    .all(|(index, (raw, clean))| {
                        let at = pointer.len();
                        pointer.push('/');
                        pointer.push_str(&index.to_string());
                        let same_shape = protocol_rewrites(raw, clean, protocol, pointer, held);
                        #[cfg_attr(
                            octocode_clippy_ratchet,
                            expect(
                                clippy::disallowed_methods,
                                reason = "Restore the parent JSON pointer after visiting a child; retained evidence was cloned into held"
                            )
                        )]
                        {
                            pointer.truncate(at);
                        }
                        same_shape
                    })
        }
        (raw, clean) => {
            if protocol && raw != clean {
                held.push((pointer.clone(), raw.clone()));
            }
            true
        }
    }
}

#[cfg(test)]
mod tests;
