//! Provider evidence retained only for explicitly emitted LSP continuations.
//!
//! A later page renders from the server's answers as written, as the first
//! page did, so its rows equal a whole pass. The store keeps the answers as
//! the output gate leaves them ([`ContentSecurity::seal_output`]), so no
//! credential a server returned (hover text, symbol details) reaches it:
//! where the gate rewrote a value, the server's own bytes stay in this
//! process only ([`Held`]) and are put back when a page opens. Data a later
//! page sends back to the server (hierarchy items, opaque `data`, URIs)
//! stays byte-exact the same way. A page read after a restart, whose held
//! bytes are gone, restarts instead of showing or sending a rewritten value.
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

/// The exact provider rung that answered Page 1 of a continuation chain, so
/// Page 2+ stays on the same rung without `staleSnapshot` even if a language
/// server finishes warming in the background between pages.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(super) enum PinnedProvider {
    Server { key: String },
    Ide,
    Syntax,
}

tokio::task_local! {
    /// Task-local slot carrying the pinned provider rung for the current page:
    /// initialized from the opened continuation (if any) and updated by the
    /// rung that answered Page 1 before `ContinuationAnswers::retain` saves it.
    pub(super) static PINNED_PROVIDER: std::cell::RefCell<Option<PinnedProvider>>;
}

/// Record the provider rung that answered the current page.
pub(super) fn pin_provider(provider: PinnedProvider) {
    let _ = PINNED_PROVIDER.try_with(|slot| {
        *slot.borrow_mut() = Some(provider);
    });
}

/// Read the pinned provider rung for the current page, if any.
pub(super) fn pinned_provider() -> Option<PinnedProvider> {
    PINNED_PROVIDER
        .try_with(|slot| slot.borrow().clone())
        .ok()
        .flatten()
}

#[derive(Clone, Serialize, Deserialize)]
struct Selected {
    query: LspSearchQuery,
    revision: String,
    /// The content digest of the answers blob the page reads
    /// ([`Stored::Answers`]): the gated answers and the server bytes held
    /// for them, so two answers that gate alike but differ in held bytes are
    /// two blobs.
    answers: String,
    /// JSON pointers (into `answers`) of the values the gate rewrote:
    /// `answers` holds them gated; their server bytes are [`Held`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    held: Vec<String>,
    /// The provider rung that answered Page 1, pinned for all subsequent pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider: Option<PinnedProvider>,
}

/// What the continuation store keeps: a continuation's selection, or the
/// answers blob selections name by digest.
#[derive(Clone, Serialize, Deserialize)]
enum Stored {
    Page(Box<Selected>),
    Answers(ProviderAnswers),
}

/// The server's bytes of the values a [`Selected`] holds gated, by
/// pointer, in this process only: a page shows them and sends them back to
/// the server as written, and no store writes them.
type Held = Vec<(String, Value)>;

/// What [`ContinuationAnswers::open`] restored: the answers the page starts
/// from (shared by `Arc` so unchanged replays avoid cloning), the blob and
/// held pointers they came from, and the provider rung pinned on Page 1.
pub(super) struct Opened {
    answers: Arc<ProviderAnswers>,
    blob: String,
    held: Vec<String>,
    provider: Option<PinnedProvider>,
}

impl Opened {
    pub(super) fn provider(&self) -> Option<PinnedProvider> {
        self.provider.clone()
    }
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
            namespace: "lsp-selected-answers-v3".into(),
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
        let opened_answers = Arc::new(answers.clone());
        let opened = Opened {
            answers: opened_answers,
            blob: saved.answers.clone(),
            held: saved.held.clone(),
            provider: saved.provider.clone(),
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
        let provider = pinned_provider();
        self.retain_with_provider(row, scope, opened, provider.as_ref(), deadline)
    }

    pub(super) fn retain_with_provider(
        &self,
        row: &mut Value,
        scope: &ResponseScope,
        opened: Option<&Opened>,
        provider: Option<&PinnedProvider>,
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
            // Fast-path: avoid cloning `ProviderAnswers` when the page
            // recorded nothing new and the existing blob can be refreshed.
            let blob = {
                let guard = answers
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(opened) = opened
                    && guard.same_as(&opened.answers)
                {
                    let key = self.blob_key(&opened.blob);
                    if self.store.refresh(&key)
                        && (opened.held.is_empty() || self.held.refresh(&key))
                    {
                        Some((opened.blob.clone(), opened.held.clone()))
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            let blob = match blob {
                Some(existing) => existing,
                None => {
                    let cloned = answers
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .clone();
                    self.stored_blob(&cloned, opened, deadline)?
                }
            };
            for path in paths {
                if let Some(call) = output.pointer_mut(&path) {
                    self.retain_call(call, &scope.generation, &blob, provider, deadline)?;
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
        // Stream-serialize `(&gated, &held)` in one pass to compute the exact
        // tuple SHA-256 digest and per-part byte sizes with 0 intermediate Value clones.
        let mut writer = CountingHashWriter::default();
        writer.hasher.update(b"[");
        serde_json::to_writer(&mut writer, gated.as_ref()).map_err(|_| encode_failure())?;
        let gated_bytes = writer.bytes;
        writer.hasher.update(b",");
        let before_held = writer.bytes;
        serde_json::to_writer(&mut writer, &held).map_err(|_| encode_failure())?;
        let held_bytes = writer.bytes.saturating_sub(before_held);
        writer.hasher.update(b"]");
        let blob = hex::encode(writer.hasher.finalize());
        let key = self.blob_key(&blob);
        let mut retained = true;
        if !held.is_empty() && !self.held.refresh(&key) {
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
            retained = self
                .store
                .put_until(
                    deadline,
                    key,
                    Stored::Answers(gated.into_owned()),
                    gated_bytes,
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
        provider: Option<&PinnedProvider>,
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
                    provider: provider.cloned(),
                };
                // The blob's digest names the answers and their held bytes.
                let mut writer = CountingHashWriter::default();
                serde_json::to_writer(&mut writer, &selected).map_err(|_| encode_failure())?;
                let bytes = writer.bytes;
                let snapshot = hex::encode(writer.hasher.finalize());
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

/// Streaming SHA-256 writer that also counts serialized UTF-8 bytes in one pass.
#[derive(Default)]
struct CountingHashWriter {
    hasher: octocode_engine::digest::HashWriter,
    bytes: usize,
}

impl std::io::Write for CountingHashWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.hasher.update(buf);
        self.bytes = self.bytes.saturating_add(buf.len());
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Read-only check matching `ContentSecurity::new().seal_output(raw, false, ...)`:
/// returns `true` iff every object key and string leaf in `answers` passes
/// `sanitize_leaf` unchanged, letting the common clean path borrow `answers`
/// with 0 clones.
fn answers_are_clean(answers: &ProviderAnswers) -> bool {
    let security = ContentSecurity::new();
    let mut checked_keys = std::collections::HashSet::<&str, foldhash::fast::FixedState>::default();
    let is_clean_str = |text: &str| {
        security
            .sanitize_leaf(text)
            .is_none_or(|clean| clean == text)
    };
    fn value_clean<'a>(
        value: &'a Value,
        checked_keys: &mut std::collections::HashSet<&'a str, foldhash::fast::FixedState>,
        is_clean_str: &impl Fn(&str) -> bool,
    ) -> bool {
        match value {
            Value::String(text) => is_clean_str(text),
            Value::Array(items) => items
                .iter()
                .all(|item| value_clean(item, checked_keys, is_clean_str)),
            Value::Object(fields) => fields.iter().all(|(key, child)| {
                let key_ok = !checked_keys.insert(key.as_str()) || is_clean_str(key);
                key_ok && value_clean(child, checked_keys, is_clean_str)
            }),
            _ => true,
        }
    }
    answers.entries().iter().all(|(key, value)| {
        let key_ok = !checked_keys.insert(key.as_str()) || is_clean_str(key);
        key_ok && value_clean(value, &mut checked_keys, &is_clean_str)
    })
}

/// `answers` through the output gate, with the server's bytes of each
/// value the gate rewrote (see [`rewrites`]). On the clean path, borrows
/// `answers` directly with 0 clones. A gate that changed the answer's shape
/// (a key) leaves nothing to restore by pointer: no continuation is issued.
fn sealed<'a>(
    answers: &'a ProviderAnswers,
) -> Result<(std::borrow::Cow<'a, ProviderAnswers>, Held), LspFailure> {
    if answers_are_clean(answers) {
        return Ok((std::borrow::Cow::Borrowed(answers), Held::new()));
    }
    let raw = serde_json::to_value(answers).map_err(|_| encode_failure())?;
    let clean = ContentSecurity::new()
        .seal_output(raw.clone(), false, || Ok::<_, std::convert::Infallible>(()))
        .unwrap_or_else(|never| match never {})
        .into_value();
    if raw == clean {
        return Ok((std::borrow::Cow::Borrowed(answers), Held::new()));
    }
    let mut held = Held::new();
    if !rewrites(&raw, &clean, &mut String::new(), &mut held) {
        return Err(failure(
            ErrorCode::ContentSecurityLimit,
            "The output gate changed the shape of the language server's answer, so it cannot be retained and no continuation was issued. Request a narrower answer (a smaller line window, another anchor or operation) that fits one page.",
        ));
    }
    let clean = serde_json::from_value(clean).map_err(|_| encode_failure())?;
    Ok((std::borrow::Cow::Owned(clean), held))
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
/// the gate rewrote. `false` when `clean` differs from `raw` in shape: an
/// object key or an array length.
fn rewrites(raw: &Value, clean: &Value, pointer: &mut String, held: &mut Held) -> bool {
    match (raw, clean) {
        (Value::Object(raw), Value::Object(clean)) => {
            if raw.len() != clean.len() || raw.keys().any(|key| !clean.contains_key(key)) {
                return false;
            }
            raw.iter().all(|(key, value)| {
                let at = pointer.len();
                pointer.push('/');
                pointer.push_str(&octocode_runtime_base::json_pointer::escape(key));
                let same_shape = rewrites(value, &clean[key], pointer, held);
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
                        let same_shape = rewrites(raw, clean, pointer, held);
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
            if raw != clean {
                held.push((pointer.clone(), raw.clone()));
            }
            true
        }
    }
}

#[cfg(test)]
mod tests;
