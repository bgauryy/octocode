//! Saved `documentSymbols`, `workspaceSymbol` and `definition` answers
//! (`cache/lsp-symbols` under the Octocode home), DEFLATE-framed by
//! [`CompressedCodec`].
//!
//! A language server still loading its project answers late, and no server
//! keeps its index across restarts. An outline depends on one file and a
//! workspace-symbol answer on the workspace's files and the query, so each
//! complete live answer is kept on disk under a key naming all it depends
//! on. A later request whose server is not ready answers from it at once,
//! with a warning saying so, and starts that server in the background
//! ([`super::prewarm`]). A ready server always answers live: one with no work
//! open, or one that waited out the load of the request's file, whatever
//! work it began since ([`server_ready`]).
//!
//! The key never names a language, so every server, built in or from
//! `lsp-servers.json`, is served alike:
//!
//! - the server ([`server_identity_with_key`]): its pool key
//!   ([`canonical_lsp_key`](octocode_lsp::pool::canonical_lsp_key):
//!   workspace root, arguments, initialization options, the launch it
//!   resolves to), with the size and modification time of its program and of
//!   each argument naming a file (a script it runs): a new build or option
//!   set misses;
//! - `documentSymbols`: the file's path and the digest of the text the
//!   server is sent ([`outline_key`]);
//! - `workspaceSymbol`: the query and the workspace fingerprint
//!   ([`workspace_fingerprint`], [`workspace_key`]);
//! - `definition`: the anchor file and position and the workspace
//!   fingerprint, which stamps the anchor file too ([`definition_key`]).
//!   Only a complete answer of one hop (no failed hop, nothing withheld) is
//!   saved.
//!
//! Nothing saved includes or depends on dependencies or generated files: the
//! fingerprint walks under the scope walk's default prune, a file under a
//! pruned directory or with a generated name is never saved
//! ([`savable_file`]), and a workspace or definition answer is saved only
//! when every file it names is one the fingerprint covers. What is saved is the server's raw
//! answer: a hit renders through the live answer's own path and filters, so it
//! shows exactly what the live answer would.
//!
//! Persistent storage only: memory storage supplies no directory, so nothing
//! is read or written.
//!
//! A host that serves later calls (the MCP server, the warm server) writes a
//! new answer after its reply ([`SavedSymbols::writing_after_reply`]); a
//! one-shot run writes it before, since its process ends with the call. A
//! write a closing process abandons is a later miss, never a torn entry.
use super::*;
use octocode_engine::search::walk::GlobalIgnore;
use octocode_lsp::types::LspLanguageServerConfig;
use octocode_runtime_base::cache::{CacheClass, CacheKey, CompressedCodec, Directory, Store};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

/// The store's namespace; the layout's version is the directory's.
const NAMESPACE: &str = "lsp-symbols";

/// An entry unused this long is dropped by maintenance: a later live answer
/// saves it again. The store's byte budget bounds it too.
const UNUSED_RETENTION: CacheClass = octocode_runtime_base::cache::UNUSED_ANSWER_RETENTION;

/// The warning of an outline answered from the store.
pub(super) const OUTLINE_SAVED: &str = "Answered from the outline saved for this unchanged file; the language server is still loading.";

/// The warning of workspace symbols answered from the store.
pub(super) const WORKSPACE_SAVED: &str = "Answered from the workspace symbols saved for this unchanged workspace; the language server is still loading.";

/// The warning of a definition answered from the store.
pub(super) const DEFINITION_SAVED: &str = "Answered from the definition saved for this unchanged workspace; the language server is still loading.";

/// The store of saved symbol answers. The default keeps nothing.
#[derive(Clone, Default)]
pub struct SavedSymbols {
    store: Option<Arc<Store<Saved, CompressedCodec>>>,
    dir: Option<PathBuf>,
    /// A new answer is written after the reply instead of before it.
    after_reply: bool,
    /// Tests: a write waits until this opens ([`Self::gated`]).
    #[cfg(test)]
    gate: Option<Arc<WriteGate>>,
}

/// Tests: what a write waits for before it starts.
#[cfg(test)]
#[derive(Debug)]
pub(super) struct WriteGate {
    opened: Mutex<std::sync::mpsc::Receiver<()>>,
    within: std::time::Duration,
}

impl std::fmt::Debug for SavedSymbols {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavedSymbols")
            .field("dir", &self.dir)
            .field("after_reply", &self.after_reply)
            .finish_non_exhaustive()
    }
}

impl SavedSymbols {
    /// The store in `dir`; `None` keeps nothing (memory storage).
    #[must_use]
    pub fn new(dir: Option<PathBuf>) -> Self {
        let budget = Directory::LspSymbols.budget();
        Self {
            store: dir
                .clone()
                .map(|dir| Arc::new(Store::new(budget, Some(dir)))),
            dir,
            after_reply: false,
            #[cfg(test)]
            gate: None,
        }
    }

    /// This store, writing a new answer after the reply that carries it when
    /// `after_reply`: for a host that serves later calls, whose process
    /// outlives the reply.
    #[must_use]
    pub fn writing_after_reply(self, after_reply: bool) -> Self {
        Self {
            after_reply,
            ..self
        }
    }

    /// Whether this store keeps answers on disk.
    pub(super) fn enabled(&self) -> bool {
        self.store.is_some()
    }

    /// Whether new answers are written after the reply instead of before it.
    pub(super) fn writes_after_reply(&self) -> bool {
        self.after_reply
    }

    /// The store's directory; `None` when it keeps nothing.
    #[must_use]
    pub fn directory(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    pub(super) fn load(&self, key: &Key) -> Option<Saved> {
        let saved = self.store.as_ref()?.get(&key.0)?;
        Some(Arc::unwrap_or_clone(saved.value))
    }

    /// Keep `saved` under `key`; false when nothing was kept. An answer the
    /// gate would change is not kept ([`gate_keeps`]). A key already stored
    /// is only counted as used: it names all the answer depends on (the
    /// server build and options, the text or the workspace fingerprint), so
    /// the stored entry is this answer and is not encoded or written again.
    #[cfg(test)]
    pub(super) fn save(&self, key: &Key, saved: Saved) -> bool {
        self.save_with(key, || saved)
    }

    /// This store, each write waiting until the returned sender sends, or
    /// `within` passes: a test sees a reply return before its write.
    #[cfg(test)]
    pub(super) fn gated(self, within: std::time::Duration) -> (std::sync::mpsc::Sender<()>, Self) {
        let (open, opened) = std::sync::mpsc::channel();
        let gate = WriteGate {
            opened: Mutex::new(opened),
            within,
        };
        (
            open,
            Self {
                gate: Some(Arc::new(gate)),
                ..self
            },
        )
    }

    fn save_parts(&self, key: &Key, answer: &Value, capped_at: Option<&(usize, String)>) -> bool {
        #[cfg(test)]
        if let Some(gate) = &self.gate {
            let opened = gate.opened.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = opened.recv_timeout(gate.within);
        }
        let Some(store) = &self.store else {
            return false;
        };
        if store.refresh(&key.0) {
            return true;
        }
        if !gate_keeps_parts(answer, capped_at) {
            return false;
        }
        let saved = Saved {
            answer: answer.clone(),
            capped_at: capped_at.cloned(),
        };
        let bytes = octocode_engine::json_size::bytes(&saved).unwrap_or(usize::MAX);
        store
            .put_confirmed(key.0.clone(), saved, bytes, UNUSED_RETENTION)
            .1
    }

    /// Saves the answer `saved` builds, built only when the key is not
    /// already stored.
    #[cfg(test)]
    fn save_with(&self, key: &Key, saved: impl FnOnce() -> Saved) -> bool {
        let saved = saved();
        self.save_parts(key, &saved.answer, saved.capped_at.as_ref())
    }
}

/// A server's raw answer, as the store keeps it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Saved {
    pub(super) answer: Value,
    /// The server's own `workspace/symbol` cap and its advice, when this
    /// answer reached it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) capped_at: Option<(usize, String)>,
}

/// Whether the output gate would leave every string of `saved` (a key, a
/// symbol's name and detail, a location, the cap's advice) as the server
/// wrote it ([`ContentSecurity::sanitize_stored_leaf`](octocode_runtime_base::security::ContentSecurity::sanitize_stored_leaf)).
/// An answer it would change (a constant's initializer holding a secret) is
/// not kept: no credential a server quotes reaches the disk, and a hit is
/// the answer as written, as the live answer is shown.
fn gate_keeps_parts(answer: &Value, capped_at: Option<&(usize, String)>) -> bool {
    fn written(value: &Value, unchanged: &impl Fn(&str) -> bool) -> bool {
        match value {
            Value::String(text) => unchanged(text),
            Value::Array(items) => items.iter().all(|item| written(item, unchanged)),
            Value::Object(fields) => fields
                .iter()
                .all(|(key, field)| unchanged(key) && written(field, unchanged)),
            _ => true,
        }
    }
    let security = octocode_runtime_base::security::ContentSecurity::new();
    let unchanged = |text: &str| {
        security
            .sanitize_stored_leaf(text, None)
            .is_none_or(|clean| clean == text)
    };
    written(answer, &unchanged) && capped_at.is_none_or(|(_, advice)| unchanged(advice))
}

/// Whether `row` is a complete answer: not partial, not an error.
fn complete(row: &Value) -> bool {
    row.get("isPartial").and_then(Value::as_bool) != Some(true)
        && row.get("status").and_then(Value::as_str) != Some("error")
        && row.get("errorCode").is_none()
}

/// The raw answer a live operation received, shared with the operation (no
/// copy is taken unless the store writes it), and the server's cap it
/// reached.
struct Noted {
    answer: Arc<Value>,
    capped_at: Option<(usize, String)>,
}

type ReceiptSlot = Arc<Mutex<Option<Noted>>>;

tokio::task_local! {
    /// Where a live operation leaves the raw answer it received.
    static RECEIVED: ReceiptSlot;
}

/// Borrow the inputs of a cacheable request before probing the pool or
/// cloning any server configuration for a blocking worker.
#[derive(Clone, Copy)]
pub(super) enum Request<'a> {
    Outline(&'a Arc<source::Source>),
    Workspace(&'a str),
    Definition((u32, u32)),
}

impl SavedSymbols {
    pub(super) fn request<'a>(
        &self,
        query: &'a LspSearchQuery,
        root_only: bool,
        document: Option<&'a Arc<source::Source>>,
        at: (u32, u32),
    ) -> Option<Request<'a>> {
        if !self.enabled() || lsp_search_query::snapshot(query).is_some() {
            return None;
        }
        match lsp_search_query::op(query) {
            Op::DocumentSymbols if !root_only => Some(Request::Outline(document?)),
            Op::WorkspaceSymbol => Some(Request::Workspace(lsp_search_query::symbol_fuzzy(query)?)),
            Op::Definition if !root_only && lsp_search_query::page(query).unwrap_or(1) <= 1 => {
                Some(Request::Definition(at))
            }
            _ => None,
        }
    }
}

/// A live request only needs a receipt collector when a save is possible.
#[derive(Default)]
pub(super) struct Received(Option<ReceiptSlot>);

impl Received {
    pub(super) fn collecting() -> Self {
        Self(Some(Arc::default()))
    }

    /// Run `work`, keeping the answer it receives ([`received`]).
    pub(super) async fn scope<F: std::future::Future>(&self, work: F) -> F::Output {
        match &self.0 {
            Some(slot) => RECEIVED.scope(Arc::clone(slot), work).await,
            None => work.await,
        }
    }

    fn take(&self) -> Option<Noted> {
        self.0
            .as_ref()?
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

/// Note the raw `answer` (with the server's cap it reached) a live operation
/// received, inside [`Received::scope`]; the last one noted stands. The
/// answer is shared, not copied: only a write to the store copies it.
pub(super) fn received(answer: Arc<Value>, capped_at: Option<(usize, &str)>) {
    let _ = RECEIVED.try_with(|slot| {
        *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(Noted {
            answer,
            capped_at: capped_at.map(|(limit, advice)| (limit, advice.to_owned())),
        });
    });
}

/// A key and, for workspace symbols, the files its fingerprint covers.
struct Keyed {
    key: Key,
    covered: Option<Arc<std::collections::HashSet<PathBuf, foldhash::fast::FixedState>>>,
}

/// The store's part in one `documentSymbols` or `workspaceSymbol` request:
/// its key, computed on a blocking worker from the start of the request, so
/// the workspace walk runs beside the live request instead of before it.
pub(super) struct Lookup {
    pending: Option<tokio::task::JoinHandle<Option<Keyed>>>,
    keyed: Option<Keyed>,
    /// The request's file; `None` for a directory (workspace symbols).
    file: Option<String>,
    /// Stops the key's walk once the request no longer needs it.
    stop: Arc<AtomicBool>,
}

impl Drop for Lookup {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Lookup {
    /// Detached post-reply save for warm server replies: computes the key
    /// (including `workspace_fingerprint`) and persists the answer completely
    /// off the reply critical path so a 2 ms warm lookup never awaits a full
    /// workspace walk.
    pub(super) fn keep_deferred(
        store: &SavedSymbols,
        request: Request<'_>,
        target: &Target,
        scope: &scope::Scope,
        row: &Value,
        client: &octocode_lsp::client::NativeLspClient,
        received: &Received,
    ) {
        if !complete(row) || client.answer_state().is_none() {
            return;
        }
        let Some(noted) = received.take() else {
            return;
        };
        let key_work = key_builder(request, target, scope);
        let saving = store.clone();
        drop(tokio::task::spawn_blocking(move || {
            let Some(keyed) = key_work(&|| false) else {
                return false;
            };
            if keyed.covered.is_some() && no_symbols(&noted.answer) {
                return false;
            }
            if keyed
                .covered
                .as_ref()
                .is_some_and(|covered| !names_only(&noted.answer, covered))
            {
                return false;
            }
            saving.save_parts(&keyed.key, &noted.answer, noted.capped_at.as_ref())
        }));
    }

    /// Start computing a cacheable request's key alongside the live work.
    pub(super) fn start(request: Request<'_>, target: &Target, scope: &scope::Scope) -> Self {
        let key_work = key_builder(request, target, scope);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let work = move || key_work(&|| stopped.load(Ordering::Relaxed));
        Self {
            // The key's walk reads through the request's observation: a path
            // it stats is one stat for the whole request.
            pending: Some(tokio::task::spawn_blocking(super::observation::carried(
                work,
            ))),
            keyed: None,
            file: (!target.root_only).then(|| target.path.clone()),
            stop,
        }
    }

    /// The request's key, once computed; `None` when it has none.
    async fn keyed(
        &mut self,
        cancel: &dyn CancellationCheck,
    ) -> Result<Option<&Keyed>, LspFailure> {
        if let Some(pending) = self.pending.take() {
            self.keyed = cancellable(cancel, pending).await?.ok().flatten();
        }
        Ok(self.keyed.as_ref())
    }

    /// The saved answer of this request, when `config`'s server is not ready
    /// in `pool` for its file and one is saved.
    pub(super) async fn saved(
        &mut self,
        store: &SavedSymbols,
        pool: &LspClientPool,
        config: &LspLanguageServerConfig,
        cancel: &dyn CancellationCheck,
    ) -> Result<Option<Saved>, LspFailure> {
        if server_ready(pool, config, self.file.as_deref()).await {
            return Ok(None);
        }
        Ok(self
            .keyed(cancel)
            .await?
            .and_then(|keyed| store.load(&keyed.key)))
    }

    /// Keep the answer `received` holds when `row`, its live row, is
    /// complete, `client` had no work open when it answered (a server still
    /// loading may answer with part of the project), and every file it names
    /// is one the key covers. The write still running when this returns, if
    /// the store writes after the reply ([`SavedSymbols::writing_after_reply`]);
    /// dropping it leaves it running.
    pub(super) async fn keep(
        mut self,
        store: &SavedSymbols,
        row: &Value,
        client: &octocode_lsp::client::NativeLspClient,
        received: &Received,
        cancel: &dyn CancellationCheck,
    ) -> Result<Option<tokio::task::JoinHandle<bool>>, LspFailure> {
        if !complete(row) || client.answer_state().is_none() {
            return Ok(None);
        }
        let Some(noted) = received.take() else {
            return Ok(None);
        };
        let Some(keyed) = self.keyed(cancel).await? else {
            return Ok(None);
        };
        // An empty workspace answer may be one from a project not yet
        // loaded: a later request would be answered with it as an absence.
        if keyed.covered.is_some() && no_symbols(&noted.answer) {
            return Ok(None);
        }
        if keyed
            .covered
            .as_ref()
            .is_some_and(|covered| !names_only(&noted.answer, covered))
        {
            return Ok(None);
        }
        let (saving, key) = (store.clone(), keyed.key.clone());
        let write = tokio::task::spawn_blocking(move || {
            saving.save_parts(&key, &noted.answer, noted.capped_at.as_ref())
        });
        if store.after_reply {
            return Ok(Some(write));
        }
        let _ = write.await;
        Ok(None)
    }
}

/// Whether a `workspace/symbol` answer lists nothing.
fn no_symbols(answer: &Value) -> bool {
    answer.as_array().is_none_or(Vec::is_empty)
}

/// Blocking work to compute a saved-symbol key.
type KeyWork = Box<dyn FnOnce(&(dyn Fn() -> bool + Sync)) -> Option<Keyed> + Send>;

fn key_builder(request: Request<'_>, target: &Target, scope: &scope::Scope) -> KeyWork {
    let config = target.config.clone();
    let pool_key = target
        .pool_key
        .as_ref()
        .map(|resolved| resolved.key.clone());
    let roots = [
        PathBuf::from(&scope.root),
        PathBuf::from(&config.workspace_root),
    ];
    let global = scope.global_ignore.clone();
    match request {
        Request::Outline(document) => {
            let document = Arc::clone(document);
            let path = target.path.clone();
            Box::new(move |_stopped| {
                let roots = roots.iter().map(PathBuf::as_path).collect::<Vec<_>>();
                if !savable_file(Path::new(&path), &roots, &global) {
                    return None;
                }
                let identity = server_identity_with_key(&config, pool_key.as_deref())?;
                Some(Keyed {
                    key: outline_key(&identity, &config, &path, &document.content),
                    covered: None,
                })
            })
        }
        Request::Workspace(name) => {
            let name = name.to_owned();
            let include = scope.include.clone();
            Box::new(move |stopped| {
                let root = Path::new(&config.workspace_root);
                let [scope_root, _] = &roots;
                if !savable_dir(root, &[scope_root.as_path(), root], &global) {
                    return None;
                }
                let identity = server_identity_with_key(&config, pool_key.as_deref())?;
                let fingerprint = workspace_fingerprint(root, &include, global, stopped)?;
                Some(Keyed {
                    key: workspace_key(&identity, &config, &name, &fingerprint.digest),
                    covered: Some(fingerprint.covered),
                })
            })
        }
        Request::Definition(at) => {
            let include = scope.include.clone();
            let path = target.path.clone();
            Box::new(move |stopped| {
                let root = Path::new(&config.workspace_root);
                let [scope_root, _] = &roots;
                let roots = [scope_root.as_path(), root];
                if !savable_dir(root, &roots, &global)
                    || !savable_file(Path::new(&path), &roots, &global)
                {
                    return None;
                }
                let identity = server_identity_with_key(&config, pool_key.as_deref())?;
                let fingerprint = workspace_fingerprint(root, &include, global, stopped)?;
                // The anchor file's stamp is in the digest only when
                // the walk covered it.
                if !fingerprint.covered.contains(Path::new(&path)) {
                    return None;
                }
                Some(Keyed {
                    key: definition_key(&identity, &config, &path, at, &fingerprint.digest),
                    covered: Some(fingerprint.covered),
                })
            })
        }
    }
}

/// Whether `pool` holds a started server for `config` that is ready to
/// answer a request on `file` (none: a directory): alive, past any readiness
/// timeout, and owing no load: no work open, or `file` open with the load
/// its open started waited out ([`NativeLspClient::has_loaded_document`]),
/// as the live path then pays no wait. Work such a server begins later
/// (rust-analyzer's indexing and check phases after its first answers) is
/// no load of `file`: what answers a request does not depend on when that
/// work begins.
///
/// [`NativeLspClient::has_loaded_document`]: octocode_lsp::client::NativeLspClient::has_loaded_document
pub(super) async fn server_ready(
    pool: &LspClientPool,
    config: &LspLanguageServerConfig,
    file: Option<&str>,
) -> bool {
    let Ok(Some(client)) = pool.started(config).await else {
        return false;
    };
    client.is_alive().await
        && client.readiness() != Some(Readiness::Timeout)
        && (client.answer_state().is_some()
            || file.is_some_and(|file| client.has_loaded_document(file)))
}

/// What a saved answer's row is built from: the request's own state, as
/// `run_target` holds it before its server session.
pub(super) struct Hit<'a, 'p> {
    pub(super) query: &'a LspSearchQuery,
    pub(super) target: &'a Target,
    pub(super) scope: &'a scope::Scope,
    pub(super) document: Option<&'a source::Source>,
    pub(super) sources: &'a mut SourceCache<'p>,
    pub(super) anchor: anchor::Anchor,
    pub(super) budget: usize,
    pub(super) security: &'a octocode_runtime_base::security::ContentSecurity,
    pub(super) started: SystemTime,
    pub(super) cancel: &'a dyn CancellationCheck,
}

impl Hit<'_, '_> {
    /// The row of `saved`: rendered, annotated and closed as the live
    /// answer of the same request is, with the warning that it was saved.
    pub(super) async fn row(self, saved: Saved) -> Result<Value, Exit> {
        let Self {
            query,
            target,
            scope,
            document,
            sources,
            anchor,
            budget,
            security,
            started,
            cancel,
        } = self;
        if !scope_responses(query, scope, document, cancel).await? {
            return Ok(locations::snapshot_changed(query));
        }
        let language_id = target.config.language_id.as_deref();
        let (mut result, warning) = if lsp_search_query::op(query) == Op::Definition {
            let found =
                serde_json::from_value::<Vec<octocode_lsp::types::LspCodeSnippet>>(saved.answer)
                    .unwrap_or_default();
            let row = locations::locations(
                query,
                sources,
                "definition",
                "definitionProvider",
                found,
                budget,
                security,
                cancel,
            )
            .await;
            (row, DEFINITION_SAVED)
        } else if lsp_search_query::op(query) == Op::WorkspaceSymbol {
            let name = lsp_search_query::symbol_fuzzy(query).unwrap_or_default();
            let row = ops::WorkspaceSymbols {
                query,
                sources,
                scope,
                path: &target.path,
                root_only: target.root_only,
                budget,
                cancel,
            }
            .render(
                &saved.answer,
                name,
                saved
                    .capped_at
                    .as_ref()
                    .map(|(limit, advice)| (*limit, advice.as_str())),
            )
            .await;
            (row, WORKSPACE_SAVED)
        } else {
            let row = ops::outline_row(
                query,
                saved.answer,
                language_id,
                document.map(|source| source.content.as_str()),
                budget,
                None,
            );
            (row, OUTLINE_SAVED)
        };
        if let Some(warning) = document.and_then(|source| source.warning) {
            octocode_runtime_base::response::paging::push_warnings(
                &mut result,
                [warning.to_owned()],
            );
        }
        flag_light_load(&mut result, &target.config);
        annotate_target(
            &mut result,
            query,
            target,
            &target.config,
            scope,
            anchor.resolved_symbol,
            &|| cancel.check().is_err(),
        );
        super::anchor::Anchor::disclose(&mut result, anchor.warning, anchor.related);
        octocode_runtime_base::response::paging::push_warnings(&mut result, [warning.to_owned()]);
        let mut row = with_next(query, result);
        if lsp_search_query::snapshot(query).is_none()
            && continuations::declares_continuation(&mut row)?
        {
            // A saved answer was not read from this text.
            seal_scope_revision(query, scope, document, None, started, cancel).await?;
        }
        Ok(row)
    }
}

mod fingerprint;
mod key;

use fingerprint::{names_only, savable_dir, savable_file, workspace_fingerprint};
#[cfg(test)]
use key::server_identity;
use key::{Key, definition_key, outline_key, server_identity_with_key, workspace_key};

#[cfg(test)]
pub(super) fn server_identity_for_test(config: &LspLanguageServerConfig) -> Option<String> {
    key::server_identity(config)
}

#[cfg(test)]
mod tests;
