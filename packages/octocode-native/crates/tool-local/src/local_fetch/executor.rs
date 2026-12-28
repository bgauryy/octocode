use super::acquire::*;
use octocode_contract_types::{ErrorCode, LocalFetchQuery};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::security::ContentSecurity;
use octocode_runtime_base::security::scan::ContentScan;
pub use octocode_tools_shared::source_view::local_fetch_query;
use octocode_tools_shared::source_view::view::{FetchedSource, read_source};
use octocode_tools_shared::source_view::*;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};

type SourceRedactionMemo = Result<Option<Arc<str>>, (ErrorCode, String)>;
type FlightKey = (PathBuf, String);

/// Batch-scoped single-flight sharing across concurrent `localFetch` rows on
/// the same canonical file and security limits.
///
/// Only multi-row runtime batches opt in via [`with_batch_share`]; direct
/// single-row and standalone `execute_local_fetch` calls run independently.
#[derive(Default)]
pub struct LocalFetchBatchShare {
    repeated: Option<HashSet<PathBuf>>,
    flights: Mutex<HashMap<FlightKey, Arc<PathFlight>>>,
    file_reads: AtomicUsize,
}

impl LocalFetchBatchShare {
    /// Creates an empty batch-scoped single-flight share.
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Retain buffers only for paths another row can reuse. These names are
    /// hints only. Each worker still validates its own read before sharing.
    pub fn plan(canonical: impl IntoIterator<Item = PathBuf>) -> Option<Arc<Self>> {
        let mut seen = HashSet::new();
        let mut repeated = HashSet::new();
        for path in canonical {
            if !seen.insert(path.clone()) {
                repeated.insert(path);
            }
        }
        (!repeated.is_empty()).then(|| {
            Arc::new(Self {
                repeated: Some(repeated),
                ..Self::default()
            })
        })
    }

    /// Number of whole-file disk reads performed through this batch share.
    pub fn file_reads(&self) -> usize {
        self.file_reads.load(Ordering::Relaxed)
    }

    fn flight_for(&self, canonical: PathBuf, limits_key: String) -> Arc<PathFlight> {
        let mut flights = self.flights.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(
            flights
                .entry((canonical, limits_key))
                .or_insert_with(|| Arc::new(PathFlight::default())),
        )
    }
}

thread_local! {
    static CURRENT_BATCH_SHARE: RefCell<Option<Arc<LocalFetchBatchShare>>> = const { RefCell::new(None) };
}

struct ShareScopeGuard {
    previous: Option<Arc<LocalFetchBatchShare>>,
}

impl Drop for ShareScopeGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        CURRENT_BATCH_SHARE.with(|slot| {
            *slot.borrow_mut() = previous;
        });
    }
}

/// Runs `work` on the current worker thread with `share` active so sibling
/// `localFetch` rows of one batch coalesce file reads and content scans on
/// identical canonical paths.
pub fn with_batch_share<R>(share: &Arc<LocalFetchBatchShare>, work: impl FnOnce() -> R) -> R {
    let previous = CURRENT_BATCH_SHARE.with(|slot| slot.borrow_mut().replace(Arc::clone(share)));
    let _guard = ShareScopeGuard { previous };
    work()
}

fn active_batch_share() -> Option<Arc<LocalFetchBatchShare>> {
    CURRENT_BATCH_SHARE.with(|slot| slot.borrow().clone())
}

#[derive(Default)]
struct SharedScanMemo {
    key_blocks: OnceLock<Option<Arc<str>>>,
    source_lines: OnceLock<SourceRedactionMemo>,
}

struct BatchScan<'a, S> {
    inner: &'a S,
    memo: &'a SharedScanMemo,
}

impl<S: ContentScan> ContentScan for BatchScan<'_, S> {
    fn limits(&self) -> octocode_runtime_base::security::SourceLimits {
        self.inner.limits()
    }

    fn kept(&self) -> Option<&ContentSecurity> {
        self.inner.kept()
    }

    fn redact_key_blocks<'a>(&self, content: &'a str) -> (Cow<'a, str>, bool) {
        match self.memo.key_blocks.get_or_init(|| {
            let (out, changed) = self.inner.redact_key_blocks(content);
            changed.then(|| Arc::<str>::from(out.as_ref()))
        }) {
            Some(redacted) => (Cow::Owned(redacted.to_string()), true),
            None => (Cow::Borrowed(content), false),
        }
    }

    fn redact_source_lines<'a>(
        &self,
        source: &'a str,
        path: &Path,
    ) -> Result<(Cow<'a, str>, bool), (ErrorCode, String)> {
        match self.memo.source_lines.get_or_init(|| {
            self.inner
                .redact_source_lines(source, path)
                .map(|(out, changed)| changed.then(|| Arc::<str>::from(out.as_ref())))
        }) {
            Ok(Some(redacted)) => Ok((Cow::Owned(redacted.to_string()), true)),
            Ok(None) => Ok((Cow::Borrowed(source), false)),
            Err(error) => Err(error.clone()),
        }
    }

    fn sanitize(
        &self,
        text: &str,
        path: &Path,
    ) -> Result<(String, Vec<String>), (ErrorCode, String)> {
        self.inner.sanitize(text, path)
    }
}

#[derive(Clone)]
enum SharedFile {
    Binary { is_image: bool },
    Text(Arc<SharedText>),
}

struct SharedText {
    source: FetchedSource<'static>,
    grown: bool,
    scan_memo: SharedScanMemo,
    _memory_guard: octocode_io::memo::Reservation<'static>,
}

#[derive(Default)]
enum FlightState {
    #[default]
    Empty,
    Leading,
    Ready(SharedFile),
    Bypass,
}

#[derive(Default)]
struct PathFlight {
    state: Mutex<FlightState>,
    condvar: Condvar,
}

struct LeadGuard<'a> {
    flight: &'a PathFlight,
    settled: bool,
}

impl<'a> LeadGuard<'a> {
    fn new(flight: &'a PathFlight) -> Self {
        Self {
            flight,
            settled: false,
        }
    }

    fn publish(mut self, file: SharedFile) {
        let mut state = self
            .flight
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *state = FlightState::Ready(file);
        self.settled = true;
        drop(state);
        self.flight.condvar.notify_all();
    }
}

impl Drop for LeadGuard<'_> {
    fn drop(&mut self) {
        if self.settled {
            return;
        }
        let mut state = self
            .flight
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *state = FlightState::Bypass;
        drop(state);
        self.flight.condvar.notify_all();
    }
}

enum AcquireOutcome {
    Whole {
        validated: ValidatedRead,
        bytes: Vec<u8>,
        grown: bool,
    },
    BinarySample {
        validated: ValidatedRead,
        is_image: bool,
    },
    Direct(Box<LocalFetchResult>),
}

/// One localFetch row. `clasify`: clasify is available, so a refused image
/// names its route there.
pub fn execute_local_fetch(
    q: &LocalFetchQuery,
    paths: &impl PathAccess,
    security: &impl ContentScan,
    cancel: &impl CancellationCheck,
    window: Option<usize>,
    clasify: bool,
) -> LocalFetchResult {
    execute_local_fetch_with(
        q,
        paths,
        security,
        cancel,
        (window, clasify),
        &RegexFallback::Allowed,
    )
}

/// [`execute_local_fetch`] with `fallback`: whether an entry of a literal
/// `matchString` no line holds as text may read as the regex it holds. The
/// caller that saw the request's own fields passes
/// [`RegexFallback::Off`] when it sent `regexEngine`.
pub fn execute_local_fetch_with(
    q: &LocalFetchQuery,
    paths: &impl PathAccess,
    security: &impl ContentScan,
    cancel: &impl CancellationCheck,
    (window, clasify): (Option<usize>, bool),
    fallback: &RegexFallback,
) -> LocalFetchResult {
    if let Some(share) = active_batch_share() {
        return execute_with_batch_share(
            &share,
            q,
            paths,
            security,
            cancel,
            (window, clasify),
            fallback,
        );
    }
    execute_local_fetch_direct(q, paths, security, cancel, (window, clasify), fallback)
}

fn execute_with_batch_share(
    share: &LocalFetchBatchShare,
    q: &LocalFetchQuery,
    paths: &impl PathAccess,
    security: &impl ContentScan,
    cancel: &impl CancellationCheck,
    (window, clasify): (Option<usize>, bool),
    fallback: &RegexFallback,
) -> LocalFetchResult {
    if let Err(e) = cancel.check() {
        return LocalFetchResult::error(
            local_fetch_query::path(q).to_owned(),
            ErrorCode::Cancelled,
            e,
        );
    }
    let Ok(validated) = paths.validate_read(Path::new(local_fetch_query::path(q))) else {
        return execute_local_fetch_direct(q, paths, security, cancel, (window, clasify), fallback);
    };
    if share
        .repeated
        .as_ref()
        .is_some_and(|paths| !paths.contains(&validated.canonical))
    {
        return execute_local_fetch_direct(q, paths, security, cancel, (window, clasify), fallback);
    }
    let flight = share.flight_for(
        validated.canonical.clone(),
        format!("{:?}", security.limits()),
    );
    let mut state = flight.state.lock().unwrap_or_else(PoisonError::into_inner);
    let shared = match &*state {
        FlightState::Empty => {
            *state = FlightState::Leading;
            drop(state);
            let lead = LeadGuard::new(&flight);
            match acquire_source(q, paths, security, cancel, (window, fallback), clasify) {
                AcquireOutcome::Direct(result) => return *result,
                AcquireOutcome::BinarySample {
                    validated: leader_validated,
                    is_image,
                } => {
                    share.file_reads.fetch_add(1, Ordering::Relaxed);
                    lead.publish(SharedFile::Binary { is_image });
                    return refuse_binary_with_head(
                        q,
                        &leader_validated.display,
                        clasify && is_image,
                    );
                }
                AcquireOutcome::Whole {
                    validated: leader_validated,
                    bytes,
                    grown,
                } => {
                    share.file_reads.fetch_add(1, Ordering::Relaxed);
                    if octocode_engine::text::sniff_complete(&bytes)
                        == octocode_engine::text::BinaryVerdict::Binary
                    {
                        let is_image = octocode_engine::text::is_judgeable_image(&bytes);
                        lead.publish(SharedFile::Binary { is_image });
                        return refuse_binary_with_head(
                            q,
                            &leader_validated.display,
                            clasify && is_image,
                        );
                    }
                    // Rendering can itself request a full WHOLE_FILES ticket
                    // for a parse. Pin only memo capacity here so that this
                    // batch never waits for its own buffer to be released.
                    let Some(memory_guard) =
                        octocode_engine::memory::MEMORY.reserve(bytes.capacity())
                    else {
                        drop(lead);
                        return render_whole_text(
                            q,
                            &leader_validated,
                            (&FetchedSource::single(&bytes), grown),
                            (window, fallback),
                            security,
                            cancel,
                        );
                    };
                    let shared = SharedFile::Text(Arc::new(SharedText {
                        source: FetchedSource::grouped(bytes),
                        grown,
                        scan_memo: SharedScanMemo::default(),
                        _memory_guard: memory_guard,
                    }));
                    lead.publish(shared.clone());
                    return render_shared_file(
                        q,
                        &leader_validated,
                        &shared,
                        (window, clasify),
                        fallback,
                        security,
                        cancel,
                    );
                }
            }
        }
        FlightState::Ready(ready) => ready.clone(),
        FlightState::Bypass => {
            drop(state);
            return execute_local_fetch_direct(
                q,
                paths,
                security,
                cancel,
                (window, clasify),
                fallback,
            );
        }
        FlightState::Leading => loop {
            state = flight
                .condvar
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            if let Err(reason) = cancel.check() {
                return LocalFetchResult::error(
                    local_fetch_query::path(q).to_owned(),
                    ErrorCode::Cancelled,
                    reason,
                );
            }
            match &*state {
                FlightState::Ready(ready) => break ready.clone(),
                FlightState::Bypass | FlightState::Empty => {
                    drop(state);
                    return execute_local_fetch_direct(
                        q,
                        paths,
                        security,
                        cancel,
                        (window, clasify),
                        fallback,
                    );
                }
                FlightState::Leading => {}
            }
        },
    };
    // Followers only need the lock to obtain the shared buffer.
    drop(state);
    render_shared_file(
        q,
        &validated,
        &shared,
        (window, clasify),
        fallback,
        security,
        cancel,
    )
}

fn render_shared_file(
    q: &LocalFetchQuery,
    validated: &ValidatedRead,
    shared: &SharedFile,
    (window, clasify): (Option<usize>, bool),
    fallback: &RegexFallback,
    security: &impl ContentScan,
    cancel: &impl CancellationCheck,
) -> LocalFetchResult {
    let text = match shared {
        SharedFile::Binary { is_image } => {
            return refuse_binary_with_head(q, &validated.display, clasify && *is_image);
        }
        SharedFile::Text(text) => text,
    };
    let batch_scan = BatchScan {
        inner: security,
        memo: &text.scan_memo,
    };
    render_whole_text(
        q,
        validated,
        (&text.source, text.grown),
        (window, fallback),
        &batch_scan,
        cancel,
    )
}

fn execute_local_fetch_direct(
    q: &LocalFetchQuery,
    paths: &impl PathAccess,
    security: &impl ContentScan,
    cancel: &impl CancellationCheck,
    (window, clasify): (Option<usize>, bool),
    fallback: &RegexFallback,
) -> LocalFetchResult {
    if let Err(e) = cancel.check() {
        return LocalFetchResult::error(
            local_fetch_query::path(q).to_owned(),
            ErrorCode::Cancelled,
            e,
        );
    }
    match acquire_source(q, paths, security, cancel, (window, fallback), clasify) {
        AcquireOutcome::Direct(result) => *result,
        AcquireOutcome::BinarySample {
            validated,
            is_image,
        } => refuse_binary_with_head(q, &validated.display, clasify && is_image),
        AcquireOutcome::Whole {
            validated,
            bytes,
            grown,
        } => {
            if octocode_engine::text::sniff_complete(&bytes)
                == octocode_engine::text::BinaryVerdict::Binary
            {
                return refuse_binary_with_head(
                    q,
                    &validated.display,
                    clasify_image(clasify, &bytes),
                );
            }
            render_whole_text(
                q,
                &validated,
                (&FetchedSource::single(&bytes), grown),
                (window, fallback),
                security,
                cancel,
            )
        }
    }
}

fn acquire_source(
    q: &LocalFetchQuery,
    paths: &impl PathAccess,
    security: &impl ContentScan,
    cancel: &impl CancellationCheck,
    read: (Option<usize>, &RegexFallback),
    clasify: bool,
) -> AcquireOutcome {
    let limits = security.limits();
    // What is served is one version of the source: a read a write moved
    // while it was under way (a save in place may join the old version's
    // start to the new one's rest) is made again ([`settled`]), unless the
    // source only grew and the read is the start of one version of it
    // ([`settled_read`]).
    let mut settling = octocode_engine::text::Settling::default();
    loop {
        let (validated, file, meta) = match resolve_file(q, paths) {
            Ok(resolved) => resolved,
            Err(result) => return AcquireOutcome::Direct(result),
        };
        // Past the whole-file ceiling, only a streamed line window is served
        // (see `large_source`); past the streaming ceiling nothing is read.
        if meta.len() > crate::large_source::MAX_STREAM_SOURCE_BYTES {
            return AcquireOutcome::Direct(Box::new(source_too_large(
                local_fetch_query::path(q),
                meta.len(),
                SourceSizeLimit::Streaming,
            )));
        }
        let in_memory = meta.len() <= limits.whole_source_bytes();
        let (file, mut sample) = match read_sample(file) {
            Ok(opened) => opened,
            Err(error) => {
                return AcquireOutcome::Direct(Box::new(LocalFetchResult::error(
                    local_fetch_query::path(q).to_owned(),
                    ErrorCode::FileReadFailed,
                    error.to_string(),
                )));
            }
        };
        #[cfg(test)]
        after_sample(&validated.canonical);
        if octocode_engine::text::sniff(&sample) == octocode_engine::text::BinaryVerdict::Binary {
            let is_image = octocode_engine::text::is_judgeable_image(&sample);
            if in_memory {
                return AcquireOutcome::BinarySample {
                    validated,
                    is_image,
                };
            }
            return AcquireOutcome::Direct(Box::new(refuse_binary_with_head(
                q,
                &validated.display,
                clasify && is_image,
            )));
        }
        if !in_memory && octocode_engine::text::has_utf16_bom(&sample) {
            let mut result = LocalFetchResult::error(
                local_fetch_query::path(q).to_owned(),
                ErrorCode::FileTooLarge,
                format!(
                    "BOM-marked UTF-16 sources require a bounded whole-file decode (limit: {} bytes); this source is {} bytes.",
                    limits.whole_source,
                    meta.len()
                ),
            );
            result.terminal_limit(PartialReason::FileTooLarge);
            result.hints = vec!["Convert a copy to UTF-8 or split the source into smaller text files; line ranges do not lift this decoding limit.".into()];
            return AcquireOutcome::Direct(Box::new(result));
        }
        if !in_memory {
            let result = fetch_streamed(q, &validated, &file, &meta, read, security, cancel);
            match settled(q, &mut settling, (&file, &meta), cancel) {
                Ok(true) => return AcquireOutcome::Direct(Box::new(result)),
                Ok(false) => continue,
                Err(result) => return AcquireOutcome::Direct(result),
            }
        }
        // Reserve the whole-file buffer only after the binary sniff accepted it.
        let capacity = usize::try_from(meta.len()).map_or(BINARY_SAMPLE_BYTES, |len| len + 1);
        sample.reserve(capacity.saturating_sub(sample.len()));
        // The read stops past the cap, in case the file grew past the ceiling
        // between the stat above and this read (TOCTOU).
        let bytes = match read_rest(&file, sample, limits.whole_source_bytes(), cancel) {
            Ok(bytes) => bytes,
            Err(octocode_engine::text::ReadError::TooLarge(len)) => {
                return AcquireOutcome::Direct(Box::new(source_too_large(
                    local_fetch_query::path(q),
                    len,
                    SourceSizeLimit::InMemoryGrowth(limits.whole_source_bytes()),
                )));
            }
            Err(octocode_engine::text::ReadError::Io(error)) => {
                return AcquireOutcome::Direct(Box::new(read_failure(
                    local_fetch_query::path(q),
                    error,
                )));
            }
            Err(error @ octocode_engine::text::ReadError::NotRegular) => {
                return AcquireOutcome::Direct(Box::new(LocalFetchResult::error(
                    local_fetch_query::path(q).to_owned(),
                    ErrorCode::FileReadFailed,
                    error.to_string(),
                )));
            }
        };
        match settled_read(q, &mut settling, (&file, &meta), &bytes, cancel) {
            Ok(WholeRead::Whole) => {
                if let Some(settled) = octocode_engine::stamp::SourceStamp::settled(
                    &meta,
                    octocode_engine::stamp::settle_clock(),
                ) {
                    octocode_engine::search::trigram_index::record_bytes(
                        &validated.canonical,
                        settled,
                        &bytes,
                        None,
                    );
                }
                return AcquireOutcome::Whole {
                    validated,
                    bytes,
                    grown: false,
                };
            }
            Ok(WholeRead::Grown) => {
                return AcquireOutcome::Whole {
                    validated,
                    bytes,
                    grown: true,
                };
            }
            Ok(WholeRead::Again) => {}
            Err(result) => return AcquireOutcome::Direct(result),
        }
    }
}

fn render_whole_text(
    q: &LocalFetchQuery,
    validated: &ValidatedRead,
    (source, grown): (&FetchedSource<'_>, bool),
    (window, fallback): (Option<usize>, &RegexFallback),
    security: &impl ContentScan,
    cancel: &impl CancellationCheck,
) -> LocalFetchResult {
    let path = &validated.canonical;
    let display_path = &validated.display;
    // The first page reads under the name its row and cursor carry, so every
    // page of a walk is one read whatever path the caller passed.
    let mut named_query = q.clone();
    if let Err(error) = local_fetch_query::set_path(&mut named_query, &validated.named) {
        return LocalFetchResult::error(
            local_fetch_query::path(q).to_owned(),
            ErrorCode::ExecutionFailed,
            error.to_string(),
        );
    }
    let mut result = read_source(
        source,
        &named_query,
        (path, display_path),
        &SourceFacts {
            window,
            beside: 0,
            interior: false,
            byte_origin: None,
            file_lines: None,
            local_file: true,
        },
        security,
        cancel,
        fallback,
    );
    if let Err(error) = bind_continuation_to_source(&mut result)
        .and_then(|()| name_read_file(&mut result, q, validated))
    {
        return LocalFetchResult::error(
            local_fetch_query::path(q).to_owned(),
            ErrorCode::ExecutionFailed,
            error.to_string(),
        );
    }
    if grown {
        note_grown(&mut result, source.byte_len());
    }
    result
}

/// Bind pages and recovery of unread or unfiltered evidence to the captured
/// file version, so they cannot silently read a different source.
/// (Remote reads pin a commit SHA in their continuation instead.)
fn bind_continuation_to_source(
    result: &mut LocalFetchResult,
) -> Result<(), octocode_contract_types::error::ConversionError> {
    let snapshot = result.source_sha256.as_deref();
    if let Some(next) = result.next.as_mut() {
        for read in next.reads_of_mut(ReadSource::Page) {
            local_fetch_query::set_snapshot(&mut read.query, snapshot)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

/// Whether a binary read's `head` is an image clasify can judge, when clasify
/// is available: the refusal then names its `assets` route.
fn clasify_image(clasify: bool, head: &[u8]) -> bool {
    clasify && octocode_engine::text::is_judgeable_image(head)
}
