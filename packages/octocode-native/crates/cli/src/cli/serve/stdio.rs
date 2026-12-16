//! Persistent NDJSON stdio tool server (`octocode-mcp serve --stdio`) for
//! pinned host consumers (`@octocodeai/octocode-graph`).
//!
//! Keeps warm [`ToolRuntime`] instances (by optional `root` override) and one
//! shared [`LspClientPool`] across multiplexed JSON requests on stdin/stdout,
//! avoiding per-call OS process spawn, Mach-O/PE load, Tokio startup, config
//! disk reads, and snapshot re-decoding on every platform (Unix and Windows).

use super::pool::{
    MAX_CONNECTIONS, ManagedRuntime, Recent, RuntimeLease, bind_workspace_root_env,
    default_runtime_capacity,
};
use crate::cli::output::Printed;
use octocode_contract_types::ErrorCode;
use octocode_lsp::pool::LspClientPool;
use octocode_native::runtime::{Channel, HostOptions, RuntimeError, ToolRuntime};
use octocode_runtime_base::config::RuntimeSurface;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, Notify, Semaphore};
use tokio::task::JoinSet;

/// Largest NDJSON request line accepted on `--stdio` (16 MiB).
const MAX_STDIO_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Upper bound on accepted-but-not-yet-completed stdio tasks queued behind the
/// [`MAX_CONNECTIONS`] execution semaphore before applying `stdin` read
/// backpressure.
const MAX_QUEUED_REQUESTS: usize = 1024;

/// Upper bound on total accepted-but-not-yet-completed stdio request line bytes
/// (64 MiB) before applying `stdin` read backpressure; at least one maximum
/// 16 MiB frame is always admitted when the queue is empty.
const MAX_QUEUED_BYTES: usize = 64 * 1024 * 1024;

/// Maximum raw token bytes retained while extracting `"id"` or `"tool"` from a
/// malformed or oversized NDJSON line.
const MAX_META_TOKEN_BYTES: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged)]
enum StdioId {
    Number(serde_json::Number),
    String(String),
}

#[derive(Deserialize)]
struct StdioRequest {
    id: StdioId,
    tool: String,
    input: Value,
    #[serde(default)]
    root: Option<PathBuf>,
}

#[derive(Serialize)]
struct StdioReply {
    id: Option<StdioId>,
    exit: u8,
    stdout: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    stderr: Option<String>,
}

#[derive(Default)]
struct PipeBreak {
    broken: AtomicBool,
    notify: Notify,
}

impl PipeBreak {
    fn trip(&self) {
        if !self.broken.swap(true, Ordering::AcqRel) {
            self.notify.notify_waiters();
        }
    }

    fn is_broken(&self) -> bool {
        self.broken.load(Ordering::Acquire)
    }

    async fn broken(&self) {
        loop {
            let notified = self.notify.notified();
            if self.is_broken() {
                return;
            }
            notified.await;
        }
    }
}

#[derive(Default)]
struct ExtractedMeta {
    id: Option<StdioId>,
    tool: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TargetField {
    Id,
    Tool,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TopSlot {
    ExpectKey,
    ExpectColon(TargetField),
    ExpectValue(TargetField),
    InNumber(TargetField),
    SkipRestOfMember,
}

/// Streaming, `O(1)`-memory scanner that extracts top-level `"id"` (number or
/// string) and `"tool"` (string) from raw JSON bytes without matching nested
/// fields such as `"input":{"id":...}`.
struct FrameMetaScanner {
    meta: ExtractedMeta,
    started: bool,
    aborted: bool,
    depth: usize,
    in_string: bool,
    escaped: bool,
    capturing_string: bool,
    token_overflow: bool,
    slot: TopSlot,
    token: Vec<u8>,
}

impl Default for FrameMetaScanner {
    fn default() -> Self {
        Self {
            meta: ExtractedMeta::default(),
            started: false,
            aborted: false,
            depth: 0,
            in_string: false,
            escaped: false,
            capturing_string: false,
            token_overflow: false,
            slot: TopSlot::ExpectKey,
            token: Vec::new(),
        }
    }
}

impl FrameMetaScanner {
    fn feed(&mut self, chunk: &[u8]) {
        if self.aborted {
            return;
        }
        for &b in chunk {
            if self.aborted {
                return;
            }
            if self.in_string {
                self.step_string_byte(b);
                continue;
            }
            if self.depth == 1
                && let TopSlot::InNumber(field) = self.slot
            {
                if b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E') {
                    self.push_token_byte(b);
                    continue;
                }
                self.finish_number_token(field);
                if self.aborted {
                    return;
                }
            }
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                continue;
            }
            if !self.started {
                self.started = true;
                if b == b'{' {
                    self.depth = 1;
                    self.slot = TopSlot::ExpectKey;
                } else {
                    self.aborted = true;
                    return;
                }
                continue;
            }
            match b {
                b'"' => {
                    self.in_string = true;
                    self.escaped = false;
                    if self.depth == 1
                        && matches!(
                            self.slot,
                            TopSlot::ExpectKey
                                | TopSlot::ExpectValue(TargetField::Id | TargetField::Tool)
                        )
                    {
                        self.capturing_string = true;
                        self.token.clear();
                        self.token.push(b'"');
                        self.token_overflow = false;
                    } else {
                        self.capturing_string = false;
                        if self.depth == 1 && matches!(self.slot, TopSlot::ExpectValue(_)) {
                            self.slot = TopSlot::SkipRestOfMember;
                        }
                    }
                }
                b'{' | b'[' => {
                    if self.depth == 1 && matches!(self.slot, TopSlot::ExpectValue(_)) {
                        self.slot = TopSlot::SkipRestOfMember;
                    }
                    self.depth = self.depth.saturating_add(1);
                }
                b'}' | b']' => {
                    self.depth = self.depth.saturating_sub(1);
                    if self.depth == 0 {
                        self.aborted = true;
                        return;
                    }
                }
                _ if self.depth == 1 => match (self.slot, b) {
                    (TopSlot::ExpectColon(field), b':') => {
                        self.slot = TopSlot::ExpectValue(field);
                    }
                    (_, b',') => {
                        self.slot = TopSlot::ExpectKey;
                    }
                    (TopSlot::ExpectValue(TargetField::Id), b'-' | b'0'..=b'9') => {
                        self.token.clear();
                        self.token.push(b);
                        self.token_overflow = false;
                        self.slot = TopSlot::InNumber(TargetField::Id);
                    }
                    _ => {
                        self.slot = TopSlot::SkipRestOfMember;
                    }
                },
                _ => {}
            }
        }
    }

    fn push_token_byte(&mut self, b: u8) {
        if self.token.len() < MAX_META_TOKEN_BYTES {
            self.token.push(b);
        } else {
            self.token_overflow = true;
        }
    }

    fn step_string_byte(&mut self, b: u8) {
        if self.capturing_string {
            self.push_token_byte(b);
        }
        if self.escaped {
            self.escaped = false;
        } else if b == b'\\' {
            self.escaped = true;
        } else if b == b'"' {
            self.in_string = false;
            if self.capturing_string {
                self.finish_string_token();
                self.capturing_string = false;
            }
        }
    }

    fn finish_string_token(&mut self) {
        let parsed = (!self.token_overflow)
            .then(|| serde_json::from_slice::<String>(&self.token).ok())
            .flatten();
        match self.slot {
            TopSlot::ExpectKey => {
                let field = match parsed.as_deref() {
                    Some("id") => TargetField::Id,
                    Some("tool") => TargetField::Tool,
                    _ => TargetField::Other,
                };
                self.slot = TopSlot::ExpectColon(field);
            }
            TopSlot::ExpectValue(TargetField::Id) => {
                if let Some(id) = parsed
                    && self.meta.id.is_none()
                {
                    self.meta.id = Some(StdioId::String(id));
                }
                self.slot = TopSlot::SkipRestOfMember;
            }
            TopSlot::ExpectValue(TargetField::Tool) => {
                if let Some(tool) = parsed
                    && self.meta.tool.is_none()
                {
                    self.meta.tool = Some(tool);
                }
                self.slot = TopSlot::SkipRestOfMember;
            }
            _ => {
                self.slot = TopSlot::SkipRestOfMember;
            }
        }
        self.token.clear();
        self.token_overflow = false;
        if self.meta.id.is_some() && self.meta.tool.is_some() {
            self.aborted = true;
        }
    }

    fn finish_number_token(&mut self, field: TargetField) {
        if !self.token_overflow
            && field == TargetField::Id
            && self.meta.id.is_none()
            && let Ok(num) = serde_json::from_slice::<serde_json::Number>(&self.token)
        {
            self.meta.id = Some(StdioId::Number(num));
        }
        self.token.clear();
        self.token_overflow = false;
        self.slot = TopSlot::SkipRestOfMember;
        if self.meta.id.is_some() && self.meta.tool.is_some() {
            self.aborted = true;
        }
    }

    fn finish(mut self) -> ExtractedMeta {
        if !self.aborted
            && !self.in_string
            && self.depth == 1
            && let TopSlot::InNumber(field) = self.slot
        {
            self.finish_number_token(field);
        }
        self.meta
    }
}

enum FrameRead {
    Eof,
    Line(Vec<u8>),
    Oversized(ExtractedMeta),
}

/// Cancel-safe NDJSON line reader built on [`AsyncBufReadExt::fill_buf`].
///
/// Retains partial line state across cancelled `tokio::select!` polls while
/// draining lines over `max_line_bytes` in `O(1)` memory.
struct FrameReader<R> {
    reader: BufReader<R>,
    max_line_bytes: usize,
    buf: Vec<u8>,
    oversized: Option<FrameMetaScanner>,
}

impl<R: tokio::io::AsyncRead + Unpin> FrameReader<R> {
    fn new(input: R, max_line_bytes: usize) -> Self {
        Self {
            reader: BufReader::new(input),
            max_line_bytes,
            buf: Vec::new(),
            oversized: None,
        }
    }

    async fn next_frame(&mut self) -> std::io::Result<FrameRead> {
        loop {
            let available = self.reader.fill_buf().await?;
            if available.is_empty() {
                if let Some(scanner) = self.oversized.take() {
                    return Ok(FrameRead::Oversized(scanner.finish()));
                }
                if !self.buf.is_empty() {
                    return Ok(FrameRead::Line(std::mem::take(&mut self.buf)));
                }
                return Ok(FrameRead::Eof);
            }

            let newline_pos = available.iter().position(|&b| b == b'\n');
            let take_len = newline_pos.map_or(available.len(), |idx| idx + 1);
            let chunk = available.get(..take_len).unwrap_or(available);

            if let Some(scanner) = &mut self.oversized {
                scanner.feed(chunk);
                self.reader.consume(take_len);
                if newline_pos.is_some() {
                    let meta = self
                        .oversized
                        .take()
                        .map_or_else(ExtractedMeta::default, FrameMetaScanner::finish);
                    return Ok(FrameRead::Oversized(meta));
                }
                continue;
            }

            if self.buf.len().saturating_add(take_len) > self.max_line_bytes {
                let mut scanner = FrameMetaScanner::default();
                scanner.feed(&self.buf);
                self.buf = Vec::new();
                scanner.feed(chunk);
                self.reader.consume(take_len);
                if newline_pos.is_some() {
                    return Ok(FrameRead::Oversized(scanner.finish()));
                }
                self.oversized = Some(scanner);
                continue;
            }

            self.buf.extend_from_slice(chunk);
            self.reader.consume(take_len);
            if newline_pos.is_some() {
                return Ok(FrameRead::Line(std::mem::take(&mut self.buf)));
            }
        }
    }
}

struct PoolEntry {
    managed: Arc<ManagedRuntime>,
    stamps: super::pool::ConfigStamps,
}

struct RuntimePool {
    lsp_pool: Arc<LspClientPool>,
    process_cwd: Option<PathBuf>,
    entries: Mutex<Recent<Option<PathBuf>, PoolEntry>>,
    draining: Mutex<JoinSet<()>>,
    building: octocode_io::flight::KeyedFlight<Option<PathBuf>, ()>,
    #[cfg(test)]
    closed_calls: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    builds: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    admit_gate: Option<Arc<AdmitGate>>,
}

#[cfg(test)]
struct AdmitGate {
    admitted: std::sync::atomic::AtomicUsize,
    in_flight: std::sync::atomic::AtomicUsize,
    peak_in_flight: std::sync::atomic::AtomicUsize,
    entered: Notify,
    release: Notify,
    hold: AtomicBool,
}

#[cfg(test)]
impl AdmitGate {
    fn new(hold: bool) -> Arc<Self> {
        Arc::new(Self {
            admitted: std::sync::atomic::AtomicUsize::new(0),
            in_flight: std::sync::atomic::AtomicUsize::new(0),
            peak_in_flight: std::sync::atomic::AtomicUsize::new(0),
            entered: Notify::new(),
            release: Notify::new(),
            hold: AtomicBool::new(hold),
        })
    }
}

impl RuntimePool {
    fn new() -> Self {
        Self::with_process_cwd(std::env::current_dir().ok())
    }

    fn with_process_cwd(process_cwd: Option<PathBuf>) -> Self {
        Self {
            lsp_pool: Arc::default(),
            process_cwd: process_cwd.map(|dir| super::pool::same_dir_form(&dir)),
            entries: Mutex::new(Recent::new(default_runtime_capacity())),
            draining: Mutex::new(JoinSet::new()),
            building: octocode_io::flight::KeyedFlight::transient(),
            #[cfg(test)]
            closed_calls: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            builds: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            admit_gate: None,
        }
    }

    /// Canonicalize `root` (resolving `None` and relative paths against
    /// `self.process_cwd`) so equivalent directory spellings share one runtime.
    fn canonical_key(&self, root: &Option<PathBuf>) -> Option<PathBuf> {
        let resolved = match root {
            Some(path) if path.is_relative() => match &self.process_cwd {
                Some(base) => Some(base.join(path)),
                None => Some(path.clone()),
            },
            Some(path) => Some(path.clone()),
            None => self.process_cwd.clone(),
        };
        resolved.map(|dir| super::pool::same_dir_form(&dir))
    }

    async fn spawn_drains(&self, evicted: Vec<PoolEntry>) {
        if evicted.is_empty() {
            return;
        }
        let mut draining = self.draining.lock().await;
        while draining.try_join_next().is_some() {}
        for old in evicted {
            draining.spawn(async move {
                old.managed.drain_and_close().await;
            });
        }
    }

    async fn lease_for(&self, root: &Option<PathBuf>) -> Result<RuntimeLease, RuntimeError> {
        let key = self.canonical_key(root);
        loop {
            let ticket = self.building.join(key.clone());
            let _turn = ticket.turn().await;
            let mut stale_entry = None;
            let expired = {
                let mut entries = self.entries.lock().await;
                if let Some(entry) = entries.get(&key) {
                    if entry.stamps.is_fresh()
                        && let Some(lease) = entry.managed.try_lease()
                    {
                        return Ok(lease);
                    }
                    stale_entry = Some((
                        Arc::clone(&entry.managed),
                        entry.managed.identity().to_owned(),
                    ));
                }
                entries.expire(std::time::Instant::now())
            };
            self.spawn_drains(expired).await;

            if let Some((candidate, cached_identity)) = stale_entry {
                let check_key = key.clone();
                let current_id = tokio::task::spawn_blocking(move || {
                    resolve_stdio_identity(check_key.as_deref())
                })
                .await
                .ok()
                .flatten();
                if current_id.as_deref() == Some(cached_identity.as_str()) {
                    let mut entries = self.entries.lock().await;
                    if let Some(entry) = entries
                        .entries
                        .iter_mut()
                        .find_map(|(k, v)| (*k == key).then_some(v))
                        && entry.managed.identity() == cached_identity
                    {
                        entry.stamps.refresh();
                    }
                    if let Some(lease) = candidate.try_lease() {
                        return Ok(lease);
                    }
                }
            }

            let host = build_host_options(key.clone());
            let lsp_pool = Arc::clone(&self.lsp_pool);
            #[cfg(test)]
            self.builds.fetch_add(1, Ordering::AcqRel);
            let built = tokio::task::spawn_blocking(move || {
                ToolRuntime::from_host_with_lsp_pool(host, lsp_pool)
            })
            .await
            .map_err(|join_err| RuntimeError {
                code: ErrorCode::ExecutionFailed,
                message: format!("stdio runtime task failed: {join_err}"),
                payload: None,
                validation_issues: None,
            })??;
            crate::cli::keep_facts_for(&built);
            let identity = built.config().identity_digest();
            let stamps = super::pool::ConfigStamps::capture(&built.config().home, key.as_deref());
            let managed = ManagedRuntime::with_identity(built, identity);
            let Some(lease) = managed.try_lease() else {
                continue;
            };
            let evicted = {
                let mut entries = self.entries.lock().await;
                entries.insert_all(key.clone(), PoolEntry { managed, stamps })
            };
            self.spawn_drains(evicted).await;
            return Ok(lease);
        }
    }

    async fn close_all(&self) {
        #[cfg(test)]
        self.closed_calls.fetch_add(1, Ordering::AcqRel);
        let drained = {
            let mut entries = self.entries.lock().await;
            entries.drain()
        };
        for entry in drained {
            entry.managed.drain_and_close().await;
        }
        let mut draining = self.draining.lock().await;
        while draining.join_next().await.is_some() {}
        self.lsp_pool.clear_all().await;
    }
}

fn resolve_stdio_identity(rooted: Option<&Path>) -> Option<String> {
    use octocode_runtime_base::config::{acquire_config_input, resolve_config};
    let cwd = match rooted {
        Some(dir) => dir.to_path_buf(),
        None => std::env::current_dir().ok()?,
    };
    let os_home = std::env::home_dir()?;
    let mut env = octocode_io::env::vars_lossy();
    if let Some(dir) = rooted {
        bind_workspace_root_env(&mut env, dir);
    }
    let input = acquire_config_input(env, cwd, os_home, RuntimeSurface::Cli);
    Some(resolve_config(&input).identity_digest())
}

fn build_host_options(root: Option<PathBuf>) -> HostOptions {
    match root {
        None => HostOptions {
            surface: RuntimeSurface::Cli,
            ..HostOptions::default()
        },
        Some(rooted) => {
            let mut env: BTreeMap<String, String> = std::env::vars().collect();
            bind_workspace_root_env(&mut env, &rooted);
            HostOptions {
                cwd: Some(rooted),
                env: Some(env),
                surface: RuntimeSurface::Cli,
                ..HostOptions::default()
            }
        }
    }
}

fn bad_frame_reply(meta: ExtractedMeta, message: String, cwd: Option<&Path>) -> StdioReply {
    let tool = meta.tool.as_deref().unwrap_or("stdio");
    let error = RuntimeError {
        code: ErrorCode::InvalidInput,
        message,
        payload: None,
        validation_issues: None,
    };
    let printed = Printed::finish(tool, Err(error), true, &Value::Null, cwd);
    StdioReply {
        id: meta.id,
        exit: printed.exit,
        stdout: printed.body,
        stderr: printed.error_text,
    }
}

async fn handle_request(pool: &RuntimePool, req: StdioRequest) -> StdioReply {
    let effective_cwd = req.root.as_deref().or(pool.process_cwd.as_deref());
    let runtime = match pool.lease_for(&req.root).await {
        Ok(rt) => rt,
        Err(error) => {
            let printed = Printed::finish(&req.tool, Err(error), true, &req.input, effective_cwd);
            return StdioReply {
                id: Some(req.id),
                exit: printed.exit,
                stdout: printed.body,
                stderr: printed.error_text,
            };
        }
    };
    let req_id = match &req.id {
        StdioId::Number(num) => format!("stdio-n-{num}"),
        StdioId::String(text) => format!("stdio-s-{text}"),
    };
    let admission = match runtime.admit(req_id) {
        Ok(admitted) => admitted.requiring_persistent_continuations(),
        Err(error) => {
            let printed = Printed::finish(&req.tool, Err(error), true, &req.input, effective_cwd);
            return StdioReply {
                id: Some(req.id),
                exit: printed.exit,
                stdout: printed.body,
                stderr: printed.error_text,
            };
        }
    };
    let query = req.input.clone();
    #[cfg(test)]
    if let Some(gate) = &pool.admit_gate {
        let cur = gate.in_flight.fetch_add(1, Ordering::AcqRel) + 1;
        gate.peak_in_flight.fetch_max(cur, Ordering::AcqRel);
        gate.admitted.fetch_add(1, Ordering::AcqRel);
        gate.entered.notify_waiters();
        loop {
            let notified = gate.release.notified();
            if !gate.hold.load(Ordering::Acquire) {
                break;
            }
            notified.await;
        }
    }
    let result = runtime
        .execute(admission, req.tool.clone(), req.input, Channel::Cli)
        .await;
    #[cfg(test)]
    if let Some(gate) = &pool.admit_gate {
        gate.in_flight.fetch_sub(1, Ordering::AcqRel);
    }
    let printed = Printed::finish(&req.tool, result, true, &query, effective_cwd);
    StdioReply {
        id: Some(req.id),
        exit: printed.exit,
        stdout: printed.body,
        stderr: printed.error_text,
    }
}

async fn write_reply<W>(writer: &Mutex<W>, reply: &StdioReply, pipe_break: &PipeBreak)
where
    W: tokio::io::AsyncWrite + Unpin,
{
    let Ok(mut encoded) = serde_json::to_vec(reply) else {
        return;
    };
    encoded.push(b'\n');
    let mut out = writer.lock().await;
    if let Err(err) = out.write_all(&encoded).await {
        if err.kind() == std::io::ErrorKind::BrokenPipe {
            pipe_break.trip();
        }
        return;
    }
    if let Err(err) = out.flush().await
        && err.kind() == std::io::ErrorKind::BrokenPipe
    {
        pipe_break.trip();
    }
}

async fn shutdown_signal(#[cfg(unix)] mut terminate: Option<tokio::signal::unix::Signal>) {
    #[cfg(unix)]
    let sigterm = async {
        match &mut terminate {
            Some(signal) => {
                signal.recv().await;
            }
            None => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let sigterm = std::future::pending::<()>();

    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };

    tokio::select! {
        () = sigterm => {}
        () = ctrl_c => {}
    }
}

/// Run the multiplexed NDJSON tool loop until stdin closes, a termination
/// signal arrives, or stdout closes (`BrokenPipe`).
pub(in crate::cli) async fn run() -> u8 {
    octocode_engine::memory::MEMORY.sweep_expired_while_running();
    let pool = Arc::new(RuntimePool::new());
    #[cfg(unix)]
    let terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
    serve_stdio(
        tokio::io::stdin(),
        tokio::io::stdout(),
        pool,
        MAX_STDIO_LINE_BYTES,
        MAX_QUEUED_BYTES,
        shutdown_signal(
            #[cfg(unix)]
            terminate,
        ),
        #[cfg(test)]
        None,
    )
    .await
}

async fn serve_stdio<R, W>(
    input: R,
    output: W,
    pool: Arc<RuntimePool>,
    max_line_bytes: usize,
    max_queued_bytes: usize,
    shutdown: impl std::future::Future<Output = ()>,
    #[cfg(test)] task_len: Option<Arc<std::sync::atomic::AtomicUsize>>,
) -> u8
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let writer = Arc::new(Mutex::new(output));
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let pipe_break = Arc::new(PipeBreak::default());
    let queued_bytes = Arc::new(AtomicUsize::new(0));
    let mut frames = FrameReader::new(input, max_line_bytes);
    let mut tasks = JoinSet::new();
    tokio::pin!(shutdown);

    struct QueuedBytesGuard {
        counter: Arc<AtomicUsize>,
        bytes: usize,
    }
    impl Drop for QueuedBytesGuard {
        fn drop(&mut self) {
            self.counter.fetch_sub(self.bytes, Ordering::Release);
        }
    }

    loop {
        #[cfg(test)]
        if let Some(obs) = &task_len {
            obs.store(tasks.len(), Ordering::Release);
        }

        let can_queue = tasks.len() < MAX_QUEUED_REQUESTS
            && (tasks.is_empty() || queued_bytes.load(Ordering::Acquire) < max_queued_bytes);

        let frame = tokio::select! {
            biased;
            () = &mut shutdown => break,
            () = pipe_break.broken() => break,
            Some(_) = tasks.join_next(), if !tasks.is_empty() => continue,
            frame = frames.next_frame(), if can_queue => frame,
        };

        let raw = match frame {
            Ok(FrameRead::Eof) | Err(_) => break,
            Ok(FrameRead::Oversized(meta)) => {
                let reply = bad_frame_reply(
                    meta,
                    format!("stdio request line exceeds {max_line_bytes} byte limit"),
                    pool.process_cwd.as_deref(),
                );
                write_reply(&writer, &reply, &pipe_break).await;
                if pipe_break.is_broken() {
                    break;
                }
                continue;
            }
            Ok(FrameRead::Line(bytes)) => bytes,
        };

        if raw.iter().all(u8::is_ascii_whitespace) {
            continue;
        }

        let line = match std::str::from_utf8(&raw) {
            Ok(text) => text.trim(),
            Err(utf8_err) => {
                let mut scanner = FrameMetaScanner::default();
                scanner.feed(&raw);
                let reply = bad_frame_reply(
                    scanner.finish(),
                    format!("invalid UTF-8 in stdio request line: {utf8_err}"),
                    pool.process_cwd.as_deref(),
                );
                write_reply(&writer, &reply, &pipe_break).await;
                if pipe_break.is_broken() {
                    break;
                }
                continue;
            }
        };

        let req = match serde_json::from_str::<StdioRequest>(line) {
            Ok(req) => req,
            Err(parse_err) => {
                let mut scanner = FrameMetaScanner::default();
                scanner.feed(line.as_bytes());
                let reply = bad_frame_reply(
                    scanner.finish(),
                    format!("malformed stdio JSON request: {parse_err}"),
                    pool.process_cwd.as_deref(),
                );
                write_reply(&writer, &reply, &pipe_break).await;
                if pipe_break.is_broken() {
                    break;
                }
                continue;
            }
        };

        let frame_bytes = raw.len();
        queued_bytes.fetch_add(frame_bytes, Ordering::AcqRel);
        let bytes_guard = QueuedBytesGuard {
            counter: Arc::clone(&queued_bytes),
            bytes: frame_bytes,
        };
        let pool_ref = Arc::clone(&pool);
        let writer_ref = Arc::clone(&writer);
        let slots_ref = Arc::clone(&slots);
        let pipe_ref = Arc::clone(&pipe_break);
        tasks.spawn(async move {
            let _bytes_guard = bytes_guard;
            let Ok(permit) = slots_ref.acquire_owned().await else {
                return;
            };
            let reply = handle_request(&pool_ref, req).await;
            drop(permit);
            write_reply(&writer_ref, &reply, &pipe_ref).await;
        });

        #[cfg(test)]
        if let Some(obs) = &task_len {
            obs.store(tasks.len(), Ordering::Release);
        }
    }

    if pipe_break.is_broken() {
        slots.close();
        tasks.abort_all();
    }
    while !tasks.is_empty() {
        tokio::select! {
            joined = tasks.join_next() => {
                if joined.is_none() {
                    break;
                }
            }
            () = pipe_break.broken(), if !pipe_break.is_broken() => {
                slots.close();
                tasks.abort_all();
            }
        }
    }
    #[cfg(test)]
    if let Some(obs) = &task_len {
        obs.store(tasks.len(), Ordering::Release);
    }
    pool.close_all().await;
    0
}

#[cfg(test)]
mod tests;
