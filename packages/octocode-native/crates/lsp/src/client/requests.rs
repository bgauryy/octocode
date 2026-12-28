//! Query requests: the typed LSP methods, selected provider evidence, and the
//! content-modified retry loop.

mod methods;

pub use methods::LocationRequest;
pub(super) use methods::is_retryable_error;
use methods::{Reuse, result_id, supports_partial_results};

use super::snippets::snippets_from_locations;
use super::{
    CONTENT_MODIFIED_RETRIES, NativeLspClient, REQUEST_TIMEOUT_MS, RESPONSE_SCOPE,
    SnippetReadPolicy,
};
use crate::transport::{JsonRpcConnection, Readiness, WaitBudget};
use crate::types::LspCodeSnippet;
use crate::uri::path_to_uri;
use octocode_engine::error::{Error, Result};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::time::Duration;

impl NativeLspClient {
    pub async fn get_hover(
        &self,
        file_path: String,
        line: u32,
        character: u32,
    ) -> Result<Arc<Value>> {
        let uri = path_to_uri(&file_path)?;
        self.request(
            "textDocument/hover",
            json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }),
        )
        .await
    }

    /// A semantic request on the start of `file_path`, whose answer is of no
    /// use: tsserver answers hover, references and `workspace/symbol` from
    /// the part of a project it has loaded and builds the rest in the
    /// background, but answers a type-definition request only from the whole
    /// program. Returns once the project of the open document is loaded.
    pub async fn load_project_of(&self, file_path: String) -> Result<()> {
        let uri = path_to_uri(&file_path)?;
        self.request(
            "textDocument/typeDefinition",
            json!({
                "textDocument": { "uri": uri },
                "position": { "line": 0, "character": 0 }
            }),
        )
        .await
        .map(drop)
    }

    /// `textDocument/documentSymbol`, shared with selected provider evidence (a
    /// reused answer is not copied).
    pub async fn get_document_symbols(&self, file_path: String) -> Result<Arc<Value>> {
        let uri = path_to_uri(&file_path)?;
        self.provider_request(
            "textDocument/documentSymbol",
            json!({ "textDocument": { "uri": uri } }),
            None,
        )
        .await
    }

    pub async fn prepare_call_hierarchy(
        &self,
        file_path: String,
        line: u32,
        character: u32,
    ) -> Result<Arc<Value>> {
        let uri = path_to_uri(&file_path)?;
        self.request(
            "textDocument/prepareCallHierarchy",
            json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }),
        )
        .await
    }

    pub async fn incoming_calls(&self, item: Value) -> Result<Arc<Value>> {
        self.request("callHierarchy/incomingCalls", json!({ "item": item }))
            .await
    }

    pub async fn outgoing_calls(&self, item: Value) -> Result<Arc<Value>> {
        self.request("callHierarchy/outgoingCalls", json!({ "item": item }))
            .await
    }

    /// Project-wide fuzzy symbol search — `workspace/symbol`.
    /// Returns `WorkspaceSymbol[] | SymbolInformation[]` (raw JSON).
    /// `query` is the fuzzy name string; empty string returns all symbols.
    pub async fn workspace_symbol(&self, query: String) -> Result<Arc<Value>> {
        self.request("workspace/symbol", json!({ "query": query }))
            .await
    }

    /// [`Self::workspace_symbol`] scoped to a specific member project key in
    /// the continuation answer cache, so multi-member workspace searches never
    /// collide or wipe restored `ContinuationAnswers`.
    pub async fn workspace_symbol_for_member(
        &self,
        query: String,
        member: &str,
    ) -> Result<Arc<Value>> {
        self.provider_answer_keyed(
            "workspace/symbol",
            json!({ "query": query }),
            None,
            Reuse::Recorded,
            Some(member),
        )
        .await
    }

    /// Whether the current [`RESPONSE_SCOPE`] already holds a recorded
    /// `workspace/symbol` answer for `(query, member)`.
    #[must_use]
    pub fn has_recorded_workspace_symbol(&self, query: &str, member: &str) -> bool {
        if super::ASKING_AGAIN.try_with(|()| ()).is_ok() {
            return false;
        }
        let key = self.answer_key_with_tag(
            "workspace/symbol",
            &json!({ "query": query }),
            None,
            Some(member),
        );
        RESPONSE_SCOPE
            .try_with(|scope| {
                scope.borrow().answers.as_ref().is_some_and(|answers| {
                    answers
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .0
                        .contains_key(&key)
                })
            })
            .unwrap_or(false)
    }

    /// Prepare a type-hierarchy item at a given position — `textDocument/prepareTypeHierarchy`.
    /// Returns `TypeHierarchyItem[] | null` (raw JSON).
    pub async fn prepare_type_hierarchy(
        &self,
        file_path: String,
        line: u32,
        character: u32,
    ) -> Result<Arc<Value>> {
        let uri = path_to_uri(&file_path)?;
        self.request(
            "textDocument/prepareTypeHierarchy",
            json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }),
        )
        .await
    }

    /// Retrieve supertypes (base classes / implemented interfaces) — `typeHierarchy/supertypes`.
    /// `item` is a `TypeHierarchyItem` previously returned by `prepareTypeHierarchy`.
    pub async fn type_hierarchy_supertypes(&self, item: Value) -> Result<Arc<Value>> {
        self.request("typeHierarchy/supertypes", json!({ "item": item }))
            .await
    }

    /// Retrieve subtypes (subclasses / implementors) — `typeHierarchy/subtypes`.
    /// `item` is a `TypeHierarchyItem` previously returned by `prepareTypeHierarchy`.
    pub async fn type_hierarchy_subtypes(&self, item: Value) -> Result<Arc<Value>> {
        self.request("typeHierarchy/subtypes", json!({ "item": item }))
            .await
    }

    /// Pull diagnostics for a single file — `textDocument/diagnostic` (LSP 3.17+).
    /// Returns the full `DocumentDiagnosticReport` (`kind: "full"`, `items`).
    /// The request names the last full report's `resultId` for an open
    /// document, so a server whose diagnostics did not change answers
    /// `unchanged`, and that previous report is returned.
    /// Prefer pull diagnostics over push (`publishDiagnostics`) for agent/CLI use: you control
    /// *when* to request them and avoid a notification firehose.
    pub async fn get_diagnostics(&self, file_path: String) -> Result<Value> {
        let uri = path_to_uri(&file_path)?;
        let (call, answers) = RESPONSE_SCOPE
            .try_with(|scope| {
                let scope = scope.borrow();
                (scope.call, scope.answers.clone())
            })
            .unwrap_or_default();
        self.sync_open_documents_for(call).await?;
        // Key the continuation answer without `previousResultId` so page 2+
        // hits the exact full report pinned by page 1 even after `open_docs`
        // recorded `resultId` on page 1.
        let base_params = json!({ "textDocument": { "uri": uri } });
        let key = self.answer_key("textDocument/diagnostic", &base_params, None);
        if super::ASKING_AGAIN.try_with(|()| ()).is_err()
            && let Some(cached) = answers.as_ref().and_then(|answers| {
                answers
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0
                    .get(&key)
                    .cloned()
            })
        {
            return Ok(Arc::unwrap_or_clone(cached));
        }
        let previous = self
            .inner
            .open_docs
            .lock()
            .map_err(|_| Error::new("open_docs lock poisoned"))?
            .diagnostic_report(&uri);
        let mut params = base_params;
        if let Some(result_id) = previous.as_deref().and_then(result_id) {
            params["previousResultId"] = json!(result_id);
        }
        let report = Arc::new(self.send_request("textDocument/diagnostic", params).await?);
        let full = match (report.get("kind").and_then(Value::as_str), previous) {
            (Some("unchanged"), Some(previous)) => {
                let mut full = Arc::unwrap_or_clone(previous);
                if let Some(result_id) = report.get("resultId") {
                    full["resultId"] = result_id.clone();
                }
                Arc::new(full)
            }
            _ => report,
        };
        if full.get("kind").and_then(Value::as_str) == Some("full") && result_id(&full).is_some() {
            self.inner
                .open_docs
                .lock()
                .map_err(|_| Error::new("open_docs lock poisoned"))?
                .remember_diagnostic_report(&uri, Arc::clone(&full));
        }
        if let Some(answers) = answers {
            answers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0
                .insert(key, Arc::clone(&full));
        }
        Ok(Arc::unwrap_or_clone(full))
    }

    /// A diagnostic pull attached to an answer the server already gave.
    /// Use one activity budget for the original pull and its retries.
    /// Silence, cancellation and the caller deadline end it early.
    pub async fn get_anchor_diagnostics(
        &self,
        file_path: String,
        base_ms: u32,
    ) -> Result<Option<Value>> {
        self.connection_handle()
            .await?
            .wait_for_optional(base_ms, REQUEST_TIMEOUT_MS, self.get_diagnostics(file_path))
            .await
            .transpose()
    }

    /// Return the latest complete `textDocument/publishDiagnostics` payload for
    /// a file, waiting when the server has not published one yet: for as long
    /// as it works, until `timeout_ms` (1.5 s by default) pass with no sign of
    /// work or the caller's deadline comes (see the connection's
    /// `wait_for_push_diagnostics`).
    pub async fn get_push_diagnostics(
        &self,
        file_path: String,
        timeout_ms: Option<u32>,
    ) -> Result<Option<Value>> {
        let uri = path_to_uri(&file_path)?;
        let _activity = self.lease();
        let connection = self.connection_handle().await?;
        let min_version = self
            .inner
            .open_docs
            .lock()
            .map_err(|_| Error::new("open_docs lock poisoned"))?
            .version(&uri)
            .map(i64::from);
        // typescript-language-server debounces separate syntax, semantic
        // and suggestion notifications. Its first empty push can predate
        // the semantic pass, especially on a loaded host.
        let settle_ms = if crate::family::is_typescript_family(self.language_id()) {
            self.settle_ms(u64::from(super::OPEN_SETTLE_MS))
        } else {
            0
        };
        Ok(connection
            .wait_for_push_diagnostics(
                &[(uri, min_version)],
                timeout_ms.unwrap_or(1_500),
                settle_ms,
            )
            .await
            .pop()
            .flatten())
    }

    /// Clones the connection handle out from under the lock, releasing the
    /// guard before the caller awaits any request. This keeps the
    /// `connection` mutex uncontended (held only for the clone) so concurrent
    /// LSP requests are NOT serialized and cannot head-of-line block one
    /// another. Returns an error if the client has not been started.
    pub(super) async fn connection_handle(&self) -> Result<Arc<JsonRpcConnection>> {
        let connection = self
            .inner
            .connection
            .lock()
            .await
            .as_ref()
            .map(Arc::clone)
            .ok_or_else(|| Error::new("LSP client not initialized"))?;
        connection.ensure_alive()?;
        Ok(connection)
    }

    /// Definition, references, type-definition, or implementation locations
    /// with snippet content. Every server-supplied target path passes
    /// `policy` before any of its bytes are read; a refused path keeps its
    /// location with [`super::SNIPPET_CONTENT_WITHHELD`] as content. Reads are
    /// bounded to regular files of at most 1 MB.
    ///
    /// With `settle`, the answer is one asked at least `settle` after the
    /// call: an answer the server gave earlier (before a project load
    /// settled) is never returned, and a settled answer the response scope
    /// already holds is returned without waiting.
    pub async fn get_locations(
        &self,
        request: LocationRequest,
        file_path: String,
        line: u32,
        character: u32,
        policy: &SnippetReadPolicy,
        settle: Option<Duration>,
    ) -> Result<Vec<LspCodeSnippet>> {
        let uri = path_to_uri(&file_path)?;
        let mut params = json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        });
        if let LocationRequest::References {
            include_declaration,
        } = request
        {
            params["context"] = json!({ "includeDeclaration": include_declaration });
        }
        let result = self
            .provider_request(request.method(), params, settle)
            .await?;
        snippets_from_locations(&result, policy).await
    }

    /// The server's answer to `method`, shared with the response's recorded
    /// answers (a recorded answer is not copied): a caller copies only what
    /// it keeps or changes.
    async fn request(&self, method: &str, params: Value) -> Result<Arc<Value>> {
        self.provider_request(method, params, None).await
    }

    /// The outline of a document [`Self::open_document`] synced, asked first
    /// without waiting for a project load: an outline is usually the file's
    /// own syntax. A server may answer an empty outline until its project
    /// loads, so when the answer is empty, `content` has text, and the
    /// document still owes its open wait, this pays only that owed wait
    /// ([`Self::open_document_and_wait`]) and asks once more, recording the
    /// new answer in place of the empty one. Returns the outline and the
    /// readiness of a wait it paid.
    pub async fn get_document_symbols_settled(
        &self,
        file_path: String,
        content: &str,
    ) -> Result<(Arc<Value>, Option<Readiness>)> {
        let symbols = self.get_document_symbols(file_path.clone()).await?;
        let empty = symbols.is_null() || symbols.as_array().is_some_and(Vec::is_empty);
        let uri = path_to_uri(&file_path)?;
        let owed = self
            .inner
            .open_docs
            .lock()
            .map_err(|_| Error::new("open_docs lock poisoned"))?
            .wait_owed(&uri);
        if !empty || content.trim().is_empty() || !owed {
            return Ok((symbols, None));
        }
        if self.readiness().is_none() {
            self.wait_for_project_readiness(self.load_deadline()).await;
        }
        let readiness = self
            .open_document_and_wait(file_path, content, None, None)
            .await?;
        let symbols = self
            .provider_answer(
                "textDocument/documentSymbol",
                json!({ "textDocument": { "uri": uri } }),
                None,
                Reuse::Fresh,
            )
            .await?;
        Ok((symbols, readiness))
    }

    /// Read one method's answer from this operation's selected evidence, or
    /// ask the server and retain it for this operation's later pages.
    async fn provider_request(
        &self,
        method: &str,
        params: Value,
        settle: Option<Duration>,
    ) -> Result<Arc<Value>> {
        self.provider_answer(method, params, settle, Reuse::Recorded)
            .await
    }

    /// [`Self::provider_request`] with `reuse` choosing whether a recorded
    /// answer may stand in for asking the server.
    async fn provider_answer(
        &self,
        method: &str,
        params: Value,
        settle: Option<Duration>,
        reuse: Reuse,
    ) -> Result<Arc<Value>> {
        self.provider_answer_keyed(method, params, settle, reuse, None)
            .await
    }

    async fn provider_answer_keyed(
        &self,
        method: &str,
        params: Value,
        settle: Option<Duration>,
        reuse: Reuse,
        tag: Option<&str>,
    ) -> Result<Arc<Value>> {
        let (call, answers) = RESPONSE_SCOPE
            .try_with(|scope| {
                let scope = scope.borrow();
                (scope.call, scope.answers.clone())
            })
            .unwrap_or_default();
        // An outline depends only on the target document: refresh just that URI
        // (at most 1 stat) instead of scanning every other open document.
        if method == "textDocument/documentSymbol" {
            if let Some(uri) = params.pointer("/textDocument/uri").and_then(Value::as_str) {
                self.sync_open_document_uri_for(call, uri).await?;
            }
        } else {
            self.sync_open_documents_for(call).await?;
        }
        let settle = settle.map(|settle| self.settle(settle));
        let key = self.answer_key_with_tag(method, &params, settle, tag);
        let reuse = if super::ASKING_AGAIN.try_with(|()| ()).is_ok() {
            Reuse::Fresh
        } else {
            reuse
        };
        if reuse == Reuse::Recorded
            && let Some(value) = answers.as_ref().and_then(|answers| {
                answers
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0
                    .get(&key)
                    .cloned()
            })
        {
            return Ok(value);
        }
        if let Some(settle) = settle {
            self.inner.clock.sleep(settle).await;
        }
        let value = Arc::new(self.send_request(method, params).await?);
        if let Some(answers) = answers {
            answers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0
                .insert(key, Arc::clone(&value));
        }
        Ok(value)
    }

    /// The key a recorded answer of `method` with `params` (after `settle`)
    /// is kept under: the same for every client of one server configuration
    /// (its digest is computed once, with maps in key order), so a later
    /// client reads what an earlier one recorded. The digest identifies the
    /// request without retaining its server configuration (environment,
    /// initialization options) or parameters in the answers a continuation
    /// persists.
    pub(super) fn answer_key(
        &self,
        method: &str,
        params: &Value,
        settle: Option<Duration>,
    ) -> String {
        self.answer_key_with_tag(method, params, settle, None)
    }

    fn answer_key_with_tag(
        &self,
        method: &str,
        params: &Value,
        settle: Option<Duration>,
        tag: Option<&str>,
    ) -> String {
        let tuple = match tag {
            Some(tag) => json!([
                self.inner.config_digest,
                method,
                params,
                settle.map(|duration| duration.as_nanos()),
                tag
            ]),
            None => json!([
                self.inner.config_digest,
                method,
                params,
                settle.map(|duration| duration.as_nanos())
            ]),
        };
        octocode_engine::digest::sha256(tuple.to_string().as_bytes())
    }

    async fn send_request(&self, method: &str, params: Value) -> Result<Value> {
        // Bound the async frame depth shared by every semantic request path.
        let request: std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<Value>> + Send + '_>,
        > = Box::pin(self.send_request_inner(method, params));
        request.await
    }

    async fn send_request_inner(&self, method: &str, params: Value) -> Result<Value> {
        let _activity = self.lease();
        // Acquire a cloned handle and DROP the guard before awaiting, so the
        // request + content-modified retry loop never holds the connection
        // mutex across `.await`.
        let connection = self.connection_handle().await?;
        // One budget for the request and its content-modified retries: the
        // starvation extension (see `transport::patience`) is granted once.
        let clock = &self.inner.clock;
        let budget = WaitBudget::new(REQUEST_TIMEOUT_MS, clock.now());
        let _hint = self.inner.rust_start.as_ref().and_then(|start| {
            start.queue(method, &params, |hint| {
                connection.try_hint(super::rust_start::RANGE, hint, budget)
            })
        });
        self.request_with_retries(&connection, method, params, budget)
            .await
    }

    async fn request_with_retries(
        &self,
        connection: &JsonRpcConnection,
        method: &str,
        params: Value,
        budget: WaitBudget,
    ) -> Result<Value> {
        let clock = &self.inner.clock;
        let mut attempts = 0;
        loop {
            let response = if supports_partial_results(method) {
                connection
                    .request_with_partials(method, params.clone(), budget)
                    .await
            } else {
                connection.request(method, params.clone(), budget).await
            };
            match response {
                Ok(value) => return Ok(value),
                Err(error)
                    if is_retryable_error(&error)
                        && attempts < CONTENT_MODIFIED_RETRIES
                        && !budget.is_spent(clock.now()) =>
                {
                    attempts += 1;
                    // The server withdrew an answer computed from a state
                    // that changed: ask again once the work it reports is
                    // done, at once when it reports none, never past the
                    // request's ceiling (a caller with no deadline: one
                    // attempt's base).
                    let now = clock.now();
                    let until = budget.ceiling().unwrap_or_else(|| {
                        now + std::time::Duration::from_millis(u64::from(REQUEST_TIMEOUT_MS))
                    });
                    self.inner
                        .progress
                        .until_idle_within(until.saturating_duration_since(now))
                        .await;
                }
                Err(error) => return Err(error),
            }
        }
    }
}
