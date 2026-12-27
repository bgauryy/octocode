//! Per-request source access for `lspSearch`: every file the request reads
//! (the anchor, definition-hop targets, alias-recovery candidates, and
//! `contextLines` windows) passes the read policy once, is read once through
//! a bounded regular-file read, and is line-indexed once.
//!
//! Server-supplied URIs are untrusted: nothing here reads a path the policy
//! refuses, and the snippet reads the engine performs for location requests
//! go through [`snippet_policy`], which applies the same policy *before* the
//! engine touches the file.

use super::render::decode_uri_path;
use foldhash::{HashMap, HashMapExt, HashSet, HashSetExt};
use futures_util::{StreamExt, stream};
use octocode_engine::stamp::SourceStamp;
use octocode_engine::text::LineIndex;
use octocode_lsp::client::SnippetReadPolicy;
use octocode_runtime_base::policy::path::PathPolicy;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Upper bound on a source file synced to the language server via `didOpen`.
/// The engine's single LSP source bound: a document above this is oversize-diagnosed rather than read
/// uncapped and streamed to the server.
pub(super) const MAX_LSP_DIDOPEN_BYTES: u64 = octocode_lsp::MAX_LSP_SOURCE_BYTES;

/// Why a bounded source read failed.
#[derive(Debug)]
pub(super) enum SourceReadError {
    TooLarge(u64),
    /// Binary content ([`octocode_engine::text::Refusal::Binary`]): not a
    /// read failure, the file is not source text.
    Binary,
    Unreadable(String),
}

/// The text of a source as the language server and the resolvers see it,
/// and the warning that states how it was decoded when the file is not UTF-8
/// ([`octocode_engine::text::decode`]). Positions count this text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SourceText {
    pub(super) text: String,
    pub(super) warning: Option<&'static str>,
}

impl std::ops::Deref for SourceText {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl From<String> for SourceText {
    fn from(text: String) -> Self {
        Self {
            text,
            warning: None,
        }
    }
}

/// Read a regular file of at most [`MAX_LSP_DIDOPEN_BYTES`] through the
/// engine's bounded regular-file read (non-blocking open, `fstat` of the
/// opened handle, capped read). Blocking: async callers use
/// [`read_bounded_source_async`].
pub(super) fn read_bounded_source(path: &Path) -> Result<SourceText, SourceReadError> {
    use octocode_engine::text::ReadError;
    let bytes = octocode_engine::text::read_source(path, MAX_LSP_DIDOPEN_BYTES)
        .map_err(|error| match error {
            ReadError::TooLarge(len) => SourceReadError::TooLarge(len),
            ReadError::NotRegular => SourceReadError::Unreadable("not a regular file".into()),
            ReadError::Io(error) => SourceReadError::Unreadable(error.to_string()),
        })?
        .bytes;
    admitted_text(&bytes).map_err(|refusal| match refusal {
        octocode_engine::text::Refusal::Binary => SourceReadError::Binary,
        refusal => SourceReadError::Unreadable(refusal.to_string()),
    })
}

/// The text of `bytes` a language server syncs and the resolvers scan: the
/// engine's one admission, the rule of every reader (binary refused, UTF-8
/// or BOM-marked UTF-16 decoded, a BOM not text, other 8-bit text decoded
/// as Latin-1 or with U+FFFD, with the warning). Coordinates count the
/// decoded text, so a server that reads a non-UTF-8 file from disk may count
/// other columns.
pub(super) fn admitted_text(bytes: &[u8]) -> Result<SourceText, octocode_engine::text::Refusal> {
    octocode_engine::text::admit(bytes, octocode_engine::text::Decoding::Lenient).map(|decoded| {
        SourceText {
            text: decoded.text.into_owned(),
            warning: decoded.warning.filter(|_| {
                matches!(
                    decoded.charset,
                    octocode_engine::text::Charset::Latin1 | octocode_engine::text::Charset::Lossy
                )
            }),
        }
    })
}

/// [`read_bounded_source`] of the canonical `path` on the blocking pool,
/// with the file's settled stamp taken before the read
/// ([`Source::stamp`]): a write racing the read leaves a stamp a later
/// check sees changed.
async fn read_stamped_source(path: PathBuf) -> Result<Source, SourceReadError> {
    tokio::task::spawn_blocking(super::observation::carried(super::worker_clock::carried(
        move || {
            let stamp = std::fs::metadata(&path).ok().and_then(|meta| {
                SourceStamp::settled(&meta, octocode_engine::stamp::settle_clock())
            });
            read_bounded_source(&path).map(|read| Source::stamped(read, stamp))
        },
    )))
    .await
    .unwrap_or_else(|error| {
        Err(SourceReadError::Unreadable(format!(
            "source read task failed: {error}"
        )))
    })
}

/// [`read_bounded_source`] on the blocking pool, so a slow filesystem never
/// stalls an async worker.
pub(super) async fn read_bounded_source_async(
    path: PathBuf,
) -> Result<SourceText, SourceReadError> {
    tokio::task::spawn_blocking(move || read_bounded_source(&path))
        .await
        .unwrap_or_else(|error| {
            Err(SourceReadError::Unreadable(format!(
                "source read task failed: {error}"
            )))
        })
}

/// One read source plus its line index. Lines break on `\r\n`, `\n`, and a
/// lone `\r` (the LSP rule, via the engine's [`LineIndex`]); a final line
/// break does not start a counted line.
#[derive(Debug)]
pub(super) struct Source {
    pub(super) content: String,
    /// How a non-UTF-8 file was decoded ([`SourceText::warning`]).
    pub(super) warning: Option<&'static str>,
    /// The file's settled stamp, taken before the read: while the file
    /// still has it, it still holds `content`. `None` for a source not read
    /// from disk here, or one written within the settle window.
    pub(super) stamp: Option<SourceStamp>,
    line_starts: Vec<usize>,
}

impl Source {
    pub(super) fn new(read: impl Into<SourceText>) -> Self {
        let SourceText {
            text: content,
            warning,
        } = read.into();
        let index = LineIndex::new(&content);
        let line_starts = if content.is_empty() {
            Vec::new()
        } else {
            (0..index.content_len())
                .filter_map(|line| index.line_start(line))
                .collect()
        };
        Self {
            content,
            warning,
            stamp: None,
            line_starts,
        }
    }

    /// This source as the request's snippet reads share it.
    fn shared_text(&self) -> octocode_lsp::client::SharedText {
        octocode_lsp::client::SharedText {
            content: Arc::from(self.content.as_str()),
            warning: self.warning,
            stamp: self.stamp,
        }
    }

    /// The source read from a file that had `stamp` before the read.
    fn stamped(read: impl Into<SourceText>, stamp: Option<SourceStamp>) -> Self {
        Self {
            stamp,
            ..Self::new(read)
        }
    }

    /// Number of content lines (a trailing line break adds none).
    pub(super) fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// Text of lines `start..end` (0-based, end exclusive, clamped), each
    /// with its own line terminator.
    pub(super) fn lines(&self, start: usize, end: usize) -> &str {
        let end = end.min(self.line_count());
        if start >= end {
            return "";
        }
        let from = self.line_starts[start];
        let to = self
            .line_starts
            .get(end)
            .copied()
            .unwrap_or(self.content.len());
        self.content.get(from..to).unwrap_or_default()
    }
}

/// Request-scoped cache of policy decisions and file contents, keyed by the
/// path as the server (or query) named it.
///
/// Authorization and readability are separate: `authorized` records only
/// the read-policy decision, so an in-policy file whose content cannot be
/// loaded (too large, not UTF-8, unreadable) stays authorized and its
/// locations are kept (with the engine's "content unavailable" text) rather
/// than dropped as if the policy had refused them.
pub struct SourceCache<'a> {
    paths: &'a PathPolicy,
    /// The request's snippet reads ([`SnippetReadPolicy::shared_reads`]),
    /// under the same read policy: a file a response's snippets read is not
    /// read again here, and the anchor document read here is not read again
    /// for snippets.
    shared: Option<SnippetReadPolicy>,
    sources: HashMap<String, Option<Arc<Source>>>,
    authorized: HashMap<String, bool>,
    /// Paths whose file is larger than any source a language server is sent
    /// ([`MAX_LSP_DIDOPEN_BYTES`]).
    too_large: HashSet<String>,
    /// Files read from disk, for tests of the once-per-request read.
    #[cfg(test)]
    reads: usize,
}

impl<'a> SourceCache<'a> {
    pub fn new(paths: &'a PathPolicy) -> Self {
        Self {
            paths,
            shared: None,
            sources: HashMap::new(),
            authorized: HashMap::new(),
            too_large: HashSet::new(),
            #[cfg(test)]
            reads: 0,
        }
    }

    pub(super) fn policy(&self) -> &'a PathPolicy {
        self.paths
    }

    /// Drop cached file contents before crossing into a fallback rung after an
    /// async wait so edits made during the previous rung are always observed.
    pub(super) fn clear(&mut self) {
        self.sources.clear();
        self.authorized.clear();
        self.too_large.clear();
        self.shared = None;
    }

    /// Share this request's reads with its snippet reads (`snippets`, built
    /// with [`SnippetReadPolicy::shared_reads`] over the same read policy):
    /// each file is read once for both.
    pub(super) fn share_reads_with(&mut self, snippets: &SnippetReadPolicy) {
        for (path, source) in &self.sources {
            if let Some(source) = source {
                snippets.share_text(path, source.shared_text());
            }
        }
        self.shared = Some(snippets.clone());
    }

    /// Return an already-cached source for `path` without touching disk.
    pub(super) fn cached(&self, path: &str) -> Option<Arc<Source>> {
        self.sources.get(path).and_then(Clone::clone)
    }

    /// Snapshot already-cached sources for any of `paths` without reading disk.
    pub(super) fn snapshot_cached(&self, paths: &[String]) -> HashMap<String, Arc<Source>> {
        let mut out = HashMap::new();
        for path in paths {
            if let Some(Some(source)) = self.sources.get(path) {
                out.insert(path.clone(), Arc::clone(source));
            }
        }
        out
    }

    /// Seed the cache with a source read elsewhere only when `path` is not
    /// already present, preserving its settled [`SourceStamp`] when known.
    pub(super) fn insert_stamped_if_missing(
        &mut self,
        path: &str,
        read: impl Into<SourceText>,
        stamp: Option<SourceStamp>,
    ) {
        if !self.sources.contains_key(path) {
            let source = Arc::new(Source::stamped(read.into(), stamp));
            if let Some(shared) = &self.shared {
                shared.share_text(path, source.shared_text());
            }
            self.sources
                .insert(path.to_owned(), Some(Arc::clone(&source)));
            self.authorized.insert(path.to_owned(), true);
        }
    }

    /// Seed the cache with a source this request already read (the anchor
    /// document), so later windows reuse exactly the text sent in `didOpen`.
    pub(super) fn insert(&mut self, path: &str, read: impl Into<SourceText>) -> Arc<Source> {
        let source = Arc::new(Source::new(read));
        if let Some(shared) = &self.shared {
            shared.share_text(path, source.shared_text());
        }
        self.sources
            .insert(path.to_owned(), Some(Arc::clone(&source)));
        self.authorized.insert(path.to_owned(), true);
        source
    }

    /// The policy-authorized, bounded source of `path`, read at most once
    /// per request (off the async worker). `None` when refused, unreadable,
    /// or oversize; only a policy refusal marks the path unauthorized.
    pub(super) async fn get(&mut self, path: &str) -> Option<Arc<Source>> {
        if let Some(cached) = self.sources.get(path) {
            return cached.clone();
        }
        let canonical = self.validated(path)?;
        if let Some(source) = self.shared_source(path) {
            return Some(source);
        }
        #[cfg(test)]
        {
            self.reads += 1;
        }
        let read = read_stamped_source(canonical).await;
        self.keep(path, read)
    }

    /// The source the request's snippet reads already hold for `path`
    /// (passed by the read policy first), kept here.
    fn shared_source(&mut self, path: &str) -> Option<Arc<Source>> {
        let text = self.shared.as_ref()?.shared_text(path)?;
        let source = Arc::new(Source::stamped(
            SourceText {
                text: text.content.to_string(),
                warning: text.warning,
            },
            text.stamp,
        ));
        self.sources
            .insert(path.to_owned(), Some(Arc::clone(&source)));
        Some(source)
    }

    /// Snapshot the already-cached entries into a lock-free concurrent view
    /// backed by per-path [`tokio::sync::OnceCell`]s so parallel tasks (such
    /// as [`super::fallback_hierarchy::Fallback`]) never hold an async mutex
    /// across `spawn_blocking` disk I/O.
    pub(super) fn concurrent_view(&self) -> ConcurrentSources<'a> {
        let mut cells = HashMap::new();
        for (path, source) in &self.sources {
            let cell = Arc::new(tokio::sync::OnceCell::new());
            let _ = cell.set(source.clone());
            cells.insert(path.clone(), cell);
        }
        ConcurrentSources {
            paths: self.paths,
            shared: self.shared.clone(),
            cells: std::sync::Mutex::new(cells),
        }
    }

    /// [`Self::get`] of each of `paths`: the ones not yet read are read side
    /// by side on blocking workers (the call's share of the cores at a
    /// time), each after its read-policy check. A caller then takes each
    /// from the cache.
    pub(super) async fn read_all<'p>(&mut self, paths: impl IntoIterator<Item = &'p str>) {
        let mut asked = Vec::new();
        for path in paths {
            if self.sources.contains_key(path) || asked.iter().any(|(asked, _)| *asked == path) {
                continue;
            }
            if let Some(canonical) = self.validated(path)
                && self.shared_source(path).is_none()
            {
                #[cfg(test)]
                {
                    self.reads += 1;
                }
                asked.push((path, canonical));
            }
        }
        let width = octocode_engine::cpu::host().share();
        let read =
            stream::iter(asked.into_iter().map(|(path, canonical)| async move {
                (path, read_stamped_source(canonical).await)
            }))
            .buffered(width)
            .collect::<Vec<_>>()
            .await;
        for (path, read) in read {
            self.keep(path, read);
        }
    }

    /// The canonical path the read policy validates `path` as, recording
    /// its decision; `None` (and the path kept unreadable) when refused.
    fn validated(&mut self, path: &str) -> Option<PathBuf> {
        let validated = self.paths.validate_read(path).ok();
        self.authorized
            .entry(path.to_owned())
            .or_insert(validated.is_some());
        if validated.is_none() {
            self.sources.insert(path.to_owned(), None);
        }
        Some(validated?.canonical)
    }

    fn keep(&mut self, path: &str, read: Result<Source, SourceReadError>) -> Option<Arc<Source>> {
        let source = match read {
            Ok(source) => Some(Arc::new(source)),
            Err(SourceReadError::TooLarge(_)) => {
                self.too_large.insert(path.to_owned());
                None
            }
            Err(_) => None,
        };
        self.sources.insert(path.to_owned(), source.clone());
        source
    }

    /// Whether `path`, as the read policy validates it, still has `stamp`:
    /// then it holds the text read at that stamp, without a read. A refused
    /// path, a missing file or any other stamp is not proven.
    pub(super) fn still_stamped(&self, path: &str, stamp: &SourceStamp) -> bool {
        self.paths.validate_read(path).is_ok_and(|validated| {
            std::fs::metadata(&validated.canonical)
                .is_ok_and(|meta| SourceStamp::of(&meta).as_ref() == Some(stamp))
        })
    }

    /// Whether [`Self::get`] found `path` larger than any source a language
    /// server is sent: no server can be asked about it, which is no failure
    /// to read it.
    pub(super) fn is_too_large(&self, path: &str) -> bool {
        self.too_large.contains(path)
    }

    /// Files actually read from disk by this cache (cache hits and policy
    /// refusals are not reads).
    #[cfg(test)]
    pub(super) fn reads(&self) -> usize {
        self.reads
    }

    /// Whether a server-supplied file URI (or bare path) passes the read
    /// policy; memoized per URI. Whether its content was readable does not
    /// matter here.
    pub(super) fn uri_authorized(&mut self, uri: &str) -> bool {
        let Ok(path) = decode_uri_path(uri) else {
            return false;
        };
        if let Some(known) = self.authorized.get(&path) {
            return *known;
        }
        let allowed = self.paths.validate_read(&path).is_ok();
        self.authorized.insert(path, allowed);
        allowed
    }
}

type SourceCell = Arc<tokio::sync::OnceCell<Option<Arc<Source>>>>;

/// Lock-free (per-path `OnceCell`) concurrent source cache so parallel tasks
/// read distinct files concurrently without holding an async mutex across
/// `spawn_blocking` disk I/O, while deduplicating concurrent reads of the same
/// file.
pub(super) struct ConcurrentSources<'a> {
    paths: &'a PathPolicy,
    shared: Option<SnippetReadPolicy>,
    cells: std::sync::Mutex<HashMap<String, SourceCell>>,
}

impl<'a> ConcurrentSources<'a> {
    pub(super) fn policy(&self) -> &'a PathPolicy {
        self.paths
    }

    pub(super) async fn get(&self, path: &str) -> Option<Arc<Source>> {
        let cell = {
            let mut map = self
                .cells
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            Arc::clone(map.entry(path.to_owned()).or_default())
        };
        cell.get_or_init(|| async {
            let canonical = self.paths.validate_read(path).ok()?.canonical;
            if let Some(text) = self.shared.as_ref().and_then(|s| s.shared_text(path)) {
                return Some(Arc::new(Source::stamped(
                    SourceText {
                        text: text.content.to_string(),
                        warning: text.warning,
                    },
                    text.stamp,
                )));
            }
            let read = read_stamped_source(canonical).await.ok()?;
            let source = Arc::new(read);
            if let Some(shared) = &self.shared {
                shared.share_text(path, source.shared_text());
            }
            Some(source)
        })
        .await
        .clone()
    }
}

/// The engine-side snippet read gate: a server-returned location path is
/// read only when it passes the request's read policy, and then through its
/// canonical, policy-validated form.
pub(super) fn snippet_policy(paths: &PathPolicy) -> SnippetReadPolicy {
    let policy = paths.clone();
    SnippetReadPolicy::with_authorizer(move |path| {
        policy
            .validate_read(path)
            .ok()
            .map(|validated| validated.canonical)
    })
}

/// Authorization gate for server-controlled items that embed a file URI in a
/// nested field — `WorkspaceSymbol`/`SymbolInformation` (`location.uri`),
/// call-hierarchy calls (`from.uri`/`to.uri`), type-hierarchy items (`uri`),
/// and location links (`targetUri`). A malicious or compromised server could
/// point these at files the caller never authorized; an item whose embedded
/// URI fails the read policy is dropped. An item with no embedded location
/// carries no file path to leak and is kept.
pub(super) fn item_uri_is_authorized(item: &Value, paths: &PathPolicy) -> bool {
    PathGate::new(paths).item(item)
}

/// [`item_uri_is_authorized`] over many items, the read policy asked once
/// per distinct URI: a server's answer names the same few files many times
/// (a workspace-symbol answer, every symbol of a file), and each policy
/// check resolves the path on disk.
pub(super) struct PathGate<'a> {
    paths: &'a PathPolicy,
    known: HashMap<String, bool>,
}

impl<'a> PathGate<'a> {
    pub(super) fn new(paths: &'a PathPolicy) -> Self {
        Self {
            paths,
            known: HashMap::new(),
        }
    }

    /// Whether every file URI `item` embeds passes the read policy (see
    /// [`item_uri_is_authorized`]).
    pub(super) fn item(&mut self, item: &Value) -> bool {
        const URI_POINTERS: [&str; 5] = [
            "/uri",
            "/location/uri",
            "/from/uri",
            "/to/uri",
            "/targetUri",
        ];
        URI_POINTERS.iter().all(|pointer| {
            item.pointer(pointer)
                .and_then(Value::as_str)
                .is_none_or(|uri| self.uri(uri))
        })
    }

    fn uri(&mut self, uri: &str) -> bool {
        if let Some(known) = self.known.get(uri) {
            return *known;
        }
        let allowed = decode_uri_path(uri)
            .ok()
            .is_some_and(|path| self.paths.validate_read(path).is_ok());
        self.known.insert(uri.to_owned(), allowed);
        allowed
    }
}

/// Drop array entries whose embedded URI is not authorized. Non-array values
/// (e.g. `null`) pass through unchanged for the downstream `as_array` handling.
pub(super) fn filter_authorized_items(value: Value, paths: &PathPolicy) -> Value {
    match value {
        Value::Array(items) => {
            let mut gate = PathGate::new(paths);
            Value::Array(items.into_iter().filter(|item| gate.item(item)).collect())
        }
        other => other,
    }
}
