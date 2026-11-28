//! Saved `documentSymbols` and `workspaceSymbol` answers
//! (`cache/lsp-symbols-v1` under the Octocode home).
//!
//! A language server still loading its project answers late, and no server
//! keeps its index across restarts. An outline depends on one file and a
//! workspace-symbol answer on the workspace's files and the query, so each
//! complete live answer is kept on disk under a key naming all it depends
//! on. A later request whose server is not ready answers from it at once,
//! with a warning saying so, and starts that server in the background
//! ([`super::prewarm`]). A ready server always answers live.
//!
//! The key never names a language, so every server, built in or from
//! `lsp-servers.json`, is served alike:
//!
//! - the server ([`server_identity`]): its pool key ([`canonical_lsp_key`]:
//!   workspace root, arguments, initialization options, the launch it
//!   resolves to), with the size and modification time of its program and of
//!   each argument naming a file (a script it runs): a new build or option
//!   set misses;
//! - `documentSymbols`: the file's path and the digest of the text the
//!   server is sent ([`outline_key`]);
//! - `workspaceSymbol`: the query and the workspace fingerprint
//!   ([`workspace_fingerprint`], [`workspace_key`]).
//!
//! Nothing saved includes or depends on dependencies or generated files: the
//! fingerprint walks under the scope walk's default prune, a file under a
//! pruned directory or with a generated name is never saved
//! ([`savable_file`]), and a workspace answer is saved only when every file it
//! names is one the fingerprint covers. What is saved is the server's raw
//! answer: a hit renders through the live answer's own path and filters, so it
//! shows exactly what the live answer would.
//!
//! Persistent storage only: the runtime gives memory storage, and a run that
//! keeps local results off disk (`security.credentialFiles: allow`), no
//! directory, so nothing is read or written.
use super::*;
use octocode_engine::lsp::pool::canonical_lsp_key;
use octocode_engine::lsp::types::LspLanguageServerConfig;
use octocode_engine::search::walk::GlobalIgnore;
use octocode_runtime_base::cache::{CacheClass, CacheConfig, CacheKey, Store};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

/// The store's namespace; the layout's version is the directory's.
const NAMESPACE: &str = "lsp-symbols-v1";

/// An entry unused this long is dropped by maintenance: a later live answer
/// saves it again. The store's byte budget bounds it too.
const UNUSED_RETENTION: CacheClass = CacheClass::Idle {
    ttl: Duration::from_secs(7 * 24 * 60 * 60),
};

/// The warning of an outline answered from the store.
pub(super) const OUTLINE_SAVED: &str = "Answered from the outline saved for this unchanged file; the language server is still loading.";

/// The warning of workspace symbols answered from the store.
pub(super) const WORKSPACE_SAVED: &str = "Answered from the workspace symbols saved for this unchanged workspace; the language server is still loading.";

/// How far the workspace fingerprint walks: past either bound the workspace
/// has no fingerprint, and its symbol answers are neither read nor saved.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bound {
    /// Files the fingerprint covers.
    pub(super) files: usize,
    /// The walk's time.
    pub(super) time: Duration,
}

/// The fingerprint walk's bound.
pub(super) const WALK_BOUND: Bound = Bound {
    files: 20_000,
    time: Duration::from_millis(500),
};

/// The store of saved symbol answers. The default keeps nothing.
#[derive(Clone, Default)]
pub struct SavedSymbols {
    store: Option<Arc<Store<Saved>>>,
    dir: Option<PathBuf>,
}

impl std::fmt::Debug for SavedSymbols {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavedSymbols")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl SavedSymbols {
    /// The store in `dir`; `None` keeps nothing (memory storage).
    #[must_use]
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            store: dir
                .clone()
                .map(|dir| Arc::new(Store::new(CacheConfig::derived(), Some(dir)))),
            dir,
        }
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

    /// Keep `saved` under `key`; false when nothing was kept.
    pub(super) fn save(&self, key: &Key, saved: Saved) -> bool {
        let Some(store) = &self.store else {
            return false;
        };
        let bytes = octocode_engine::json_size::bytes(&saved).unwrap_or(usize::MAX);
        store
            .put_confirmed(key.0.clone(), saved, bytes, UNUSED_RETENTION)
            .1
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

/// An entry's identity in the store.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Key(CacheKey);

/// The identity of `config`'s server: its pool key with the stamp of its
/// program and of each argument that names a file. `None` when the program
/// is not found: no answer is read or saved for it.
pub(super) fn server_identity(config: &LspLanguageServerConfig) -> Option<String> {
    let pool = canonical_lsp_key(config).ok()?;
    let program = file_stamp(&program_path(config)?)?;
    let files = config
        .args
        .iter()
        .flatten()
        .map(Path::new)
        .filter(|arg| arg.is_absolute())
        .filter_map(file_stamp)
        .collect::<Vec<_>>();
    Some(digest(&json!({
        "pool": pool,
        "program": program,
        "files": files,
    })))
}

/// The key of `path`'s outline from the server `identity` names, for `text`,
/// the text the server is sent.
pub(super) fn outline_key(
    identity: &str,
    config: &LspLanguageServerConfig,
    path: &str,
    text: &str,
) -> Key {
    keyed(
        identity,
        &json!([
            Op::DocumentSymbols.name(),
            config.workspace_root,
            path,
            octocode_engine::digest::sha256(text.as_bytes()),
        ]),
    )
}

/// The key of the workspace symbols `query` finds on the server `identity`
/// names, over the workspace `fingerprint` digests.
pub(super) fn workspace_key(
    identity: &str,
    config: &LspLanguageServerConfig,
    query: &str,
    fingerprint: &str,
) -> Key {
    keyed(
        identity,
        &json!([
            Op::WorkspaceSymbol.name(),
            config.workspace_root,
            query,
            fingerprint
        ]),
    )
}

fn keyed(identity: &str, resource: &Value) -> Key {
    Key(CacheKey {
        namespace: NAMESPACE.to_owned(),
        scope: identity.to_owned(),
        resource: digest(resource),
    })
}

fn digest(value: &Value) -> String {
    octocode_engine::digest::sha256(value.to_string().as_bytes())
}

/// A file's path, size and modification time.
fn file_stamp(path: &Path) -> Option<(String, u64, u64)> {
    let meta = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)?;
    let stamp = octocode_engine::stamp::SourceStamp::of(&meta)?;
    Some((
        path.to_string_lossy().into_owned(),
        stamp.size,
        stamp.modified_ns,
    ))
}

/// The file `config.command` runs: the command itself when it names a path
/// (relative to the workspace root), else its first match on the call's
/// `PATH`.
fn program_path(config: &LspLanguageServerConfig) -> Option<PathBuf> {
    let command = Path::new(&config.command);
    if command.is_absolute() {
        return Some(command.to_path_buf());
    }
    if command.components().count() > 1 {
        return Some(Path::new(&config.workspace_root).join(command));
    }
    let search = config
        .env
        .as_ref()
        .and_then(|env| env.get("PATH"))
        .map(std::ffi::OsString::from)
        .or_else(|| std::env::var_os("PATH"))?;
    let suffixes: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    std::env::split_paths(&search).find_map(|dir| {
        suffixes
            .iter()
            .map(|suffix| dir.join(format!("{}{suffix}", config.command)))
            .find(|candidate| candidate.is_file())
    })
}

/// What the workspace fingerprint covers.
pub(super) struct Fingerprint {
    pub(super) digest: String,
    /// The files of the server's extensions it covers: a workspace answer
    /// naming any other file is not saved.
    pub(super) covered: HashSet<PathBuf>,
}

/// The digest over (relative path, size, modification time) of every file
/// under `root` with an extension of `include` (every file when it is empty)
/// and of every project file, walked as the scope walk walks: ignore rules,
/// hidden entries, and the default prune of dependency, build-output and
/// VCS directories; generated and minified files are left out. `None` past
/// `bound`, when `stopped` says so, when an entry cannot be read, and when a
/// covered file was written within [`scope::FRESH_MTIME`] of the walk: a
/// same-tick edit could keep its stamp.
pub(super) fn workspace_fingerprint(
    root: &Path,
    include: &[String],
    global: GlobalIgnore,
    bound: Bound,
    stopped: &dyn Fn() -> bool,
) -> Option<Fingerprint> {
    let began = Instant::now();
    let now = SystemTime::now();
    let extensions = include
        .iter()
        .filter_map(|glob| glob.strip_prefix("*."))
        .collect::<Vec<_>>();
    let mut lines = Vec::new();
    let mut covered = HashSet::new();
    let walk = octocode_tools_shared::pruned_walk_under(
        root,
        true,
        [],
        (octocode_engine::types::IgnorePolicy::default(), global),
    )
    .build();
    for entry in walk {
        if stopped() || began.elapsed() > bound.time {
            return None;
        }
        let entry = entry.ok()?;
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let path = entry.path();
        let name = path.file_name()?.to_string_lossy();
        if octocode_runtime_base::policy::discovery::generated_file_pattern(&name).is_some() {
            continue;
        }
        let family = extensions.is_empty()
            || path.extension().is_some_and(|extension| {
                extensions.contains(&extension.to_string_lossy().as_ref())
            });
        if !family && !scope::PROJECT_FILES.contains(&name.as_ref()) {
            continue;
        }
        if lines.len() >= bound.files {
            return None;
        }
        let meta = entry.metadata().ok()?;
        let written = meta.modified().ok()?;
        if !now
            .duration_since(written)
            .is_ok_and(|age| age >= scope::FRESH_MTIME)
        {
            return None;
        }
        let stamp = octocode_engine::stamp::SourceStamp::of(&meta)?;
        let relative = path.strip_prefix(root).unwrap_or(path);
        lines.push(format!(
            "{}\u{0}{}\u{0}{}",
            relative.to_string_lossy(),
            stamp.size,
            stamp.modified_ns
        ));
        if family {
            covered.insert(path.to_path_buf());
        }
    }
    lines.sort_unstable();
    Some(Fingerprint {
        digest: octocode_engine::digest::sha256(lines.join("\n").as_bytes()),
        covered,
    })
}

/// Whether an answer about `file` may be saved: it is under one of `roots`,
/// no directory between such a root and it is one the scope walk's default
/// prune drops (dependencies, build output, VCS metadata), and its name is
/// not a generated or minified file's.
pub(super) fn savable_file(file: &Path, roots: &[&Path], global: GlobalIgnore) -> bool {
    file.file_name().is_some_and(|name| {
        octocode_runtime_base::policy::discovery::generated_file_pattern(&name.to_string_lossy())
            .is_none()
    }) && file
        .parent()
        .is_some_and(|parent| savable_dir(parent, roots, global))
}

/// Whether `dir` is, or lies below, one of `roots` without passing through a
/// directory the default prune drops below that root.
fn savable_dir(dir: &Path, roots: &[&Path], global: GlobalIgnore) -> bool {
    let mut held = false;
    for root in roots {
        let Ok(relative) = dir.strip_prefix(root) else {
            continue;
        };
        held = true;
        let walk =
            octocode_runtime_base::policy::prune::OwnWalk::with_defaults(root, true, [], global);
        let mut below = root.to_path_buf();
        for component in relative.components() {
            below.push(component);
            if walk.prunes(&below, true) {
                return false;
            }
        }
    }
    held
}

/// Whether every symbol of a `workspace/symbol` `answer` lies in a file of
/// `covered`.
fn names_only(answer: &Value, covered: &HashSet<PathBuf>) -> bool {
    render::items(answer).iter().all(|symbol| {
        symbol
            .pointer("/location/uri")
            .and_then(Value::as_str)
            .is_some_and(|uri| covered.contains(Path::new(&render::uri_to_path(uri))))
    })
}

/// Whether `row` is a complete answer: not partial, not an error.
fn complete(row: &Value) -> bool {
    row.get("isPartial").and_then(Value::as_bool) != Some(true)
        && row.get("status").and_then(Value::as_str) != Some("error")
        && row.get("errorCode").is_none()
}

tokio::task_local! {
    /// Where a live operation leaves the raw answer it received.
    static RECEIVED: Arc<Mutex<Option<Saved>>>;
}

/// The raw answer the live operation of one request received, for the store.
#[derive(Clone, Default)]
pub(super) struct Received(Arc<Mutex<Option<Saved>>>);

impl Received {
    /// Run `work`, keeping the answer it receives ([`received`]).
    pub(super) async fn scope<F: std::future::Future>(&self, work: F) -> F::Output {
        RECEIVED.scope(Arc::clone(&self.0), work).await
    }

    fn take(&self) -> Option<Saved> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// Note the raw `answer` (with the server's cap it reached) a live operation
/// received, inside [`Received::scope`]; the last one noted stands.
pub(super) fn received(answer: &Value, capped_at: Option<(usize, &str)>) {
    let _ = RECEIVED.try_with(|slot| {
        *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(Saved {
            answer: answer.clone(),
            capped_at: capped_at.map(|(limit, advice)| (limit, advice.to_owned())),
        });
    });
}

/// A key and, for workspace symbols, the files its fingerprint covers.
struct Keyed {
    key: Key,
    covered: Option<HashSet<PathBuf>>,
}

/// The store's part in one `documentSymbols` or `workspaceSymbol` request:
/// its key, computed on a blocking worker from the start of the request, so
/// the workspace walk runs beside the live request instead of before it.
pub(super) struct Lookup {
    pending: Option<tokio::task::JoinHandle<Option<Keyed>>>,
    keyed: Option<Keyed>,
    /// Stops the key's walk once the request no longer needs it.
    stop: Arc<AtomicBool>,
}

impl Drop for Lookup {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Lookup {
    /// The lookup of a request the store serves: `documentSymbols` of a file
    /// that may be saved, or `workspaceSymbol` of a workspace root that may
    /// be, on a store that keeps answers.
    pub(super) fn start(
        store: &SavedSymbols,
        query: &LspSearchQuery,
        target: &Target,
        scope: &scope::Scope,
        document: Option<&Arc<source::Source>>,
    ) -> Option<Self> {
        store.store.as_ref()?;
        let config = target.config.clone();
        let roots = [
            PathBuf::from(&scope.root),
            PathBuf::from(&config.workspace_root),
        ];
        let global = scope.global_ignore;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let work: Box<dyn FnOnce() -> Option<Keyed> + Send> = match lsp_search_query::op(query) {
            Op::DocumentSymbols if !target.root_only => {
                let document = Arc::clone(document?);
                let path = target.path.clone();
                Box::new(move || {
                    let roots = roots.iter().map(PathBuf::as_path).collect::<Vec<_>>();
                    if !savable_file(Path::new(&path), &roots, global) {
                        return None;
                    }
                    let identity = server_identity(&config)?;
                    Some(Keyed {
                        key: outline_key(&identity, &config, &path, &document.content),
                        covered: None,
                    })
                })
            }
            Op::WorkspaceSymbol => {
                let name = lsp_search_query::symbol_fuzzy(query)?.to_owned();
                let include = scope.include.clone();
                Box::new(move || {
                    let root = Path::new(&config.workspace_root);
                    let [scope_root, _] = &roots;
                    if !savable_dir(root, &[scope_root.as_path(), root], global) {
                        return None;
                    }
                    let identity = server_identity(&config)?;
                    let fingerprint =
                        workspace_fingerprint(root, &include, global, WALK_BOUND, &|| {
                            stopped.load(Ordering::Relaxed)
                        })?;
                    Some(Keyed {
                        key: workspace_key(&identity, &config, &name, &fingerprint.digest),
                        covered: Some(fingerprint.covered),
                    })
                })
            }
            _ => return None,
        };
        Some(Self {
            pending: Some(tokio::task::spawn_blocking(work)),
            keyed: None,
            stop,
        })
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
    /// in `pool` and one is saved.
    pub(super) async fn saved(
        &mut self,
        store: &SavedSymbols,
        pool: &LspClientPool,
        config: &LspLanguageServerConfig,
        cancel: &dyn CancellationCheck,
    ) -> Result<Option<Saved>, LspFailure> {
        if server_ready(pool, config).await {
            return Ok(None);
        }
        Ok(self
            .keyed(cancel)
            .await?
            .and_then(|keyed| store.load(&keyed.key)))
    }

    /// Keep the answer `received` holds when `row`, its live row, is
    /// complete and every file it names is one the key covers.
    pub(super) async fn keep(
        mut self,
        store: &SavedSymbols,
        row: &Value,
        received: &Received,
        cancel: &dyn CancellationCheck,
    ) -> Result<(), LspFailure> {
        if !complete(row) {
            return Ok(());
        }
        let Some(saved) = received.take() else {
            return Ok(());
        };
        let Some(keyed) = self.keyed(cancel).await? else {
            return Ok(());
        };
        if keyed
            .covered
            .as_ref()
            .is_some_and(|covered| !names_only(&saved.answer, covered))
        {
            return Ok(());
        }
        let (store, key) = (store.clone(), keyed.key.clone());
        let _ = tokio::task::spawn_blocking(move || store.save(&key, saved)).await;
        Ok(())
    }
}

/// Whether `pool` holds a started server for `config` that is ready to
/// answer: alive, past any readiness timeout, and with no work open.
async fn server_ready(pool: &LspClientPool, config: &LspLanguageServerConfig) -> bool {
    let Ok(Some(client)) = pool.started(config).await else {
        return false;
    };
    client.is_alive().await
        && client.readiness() != Some(Readiness::Timeout)
        && client.answer_state().is_some()
}

/// Start `target`'s server in `pool` in the background and open its file,
/// as a prewarm does, so a later request finds it ready.
pub(super) fn warm(pool: &LspClientPool, target: &Target) {
    let pool = pool.shared();
    let (config, file) = (target.config.clone(), target.path.clone());
    tokio::spawn(async move {
        super::prewarm::warm(&pool, config, file).await;
    });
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
            started,
            cancel,
        } = self;
        if !scope_responses(query, scope, document, cancel).await? {
            return Ok(locations::snapshot_changed(query));
        }
        let language_id = target.config.language_id.as_deref();
        let (mut result, warning) = if lsp_search_query::op(query) == Op::WorkspaceSymbol {
            let name = lsp_search_query::symbol_fuzzy(query).unwrap_or_default();
            let row = ops::WorkspaceSymbols {
                query,
                sources,
                scope,
                path: &target.path,
                root_only: target.root_only,
                budget,
            }
            .render(
                saved.answer,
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
            seal_scope_revision(query, scope, document, started, cancel).await?;
        }
        Ok(row)
    }
}

#[cfg(test)]
mod tests;
