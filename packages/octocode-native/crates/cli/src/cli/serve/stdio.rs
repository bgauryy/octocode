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
use std::collections::{BTreeMap, HashMap, VecDeque};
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

/// Maximum buffered progress lines per request before dropping oldest advisory
/// lines on a stalled stdout consumer.
const PROGRESS_BACKLOG: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(untagged)]
enum StdioId {
    Number(serde_json::Number),
    String(String),
}

impl<'de> Deserialize<'de> for StdioId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct IdVisitor;
        impl serde::de::Visitor<'_> for IdVisitor {
            type Value = StdioId;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a JSON string or number id")
            }

            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(StdioId::Number(v.into()))
            }

            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(StdioId::Number(v.into()))
            }

            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                serde_json::Number::from_f64(v)
                    .map(StdioId::Number)
                    .ok_or_else(|| E::custom("non-finite JSON number id"))
            }

            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(StdioId::String(v.to_owned()))
            }

            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(StdioId::String(v))
            }
        }
        deserializer.deserialize_any(IdVisitor)
    }
}

struct StdioCancel {
    cancel: StdioId,
}

struct StdioRequest {
    id: StdioId,
    tool: String,
    input: Value,
    root: Option<PathBuf>,
    progress: bool,
}

enum StdioFrame {
    Cancel(StdioCancel),
    Request(StdioRequest),
}

impl<'de> Deserialize<'de> for StdioFrame {
    /// Single-pass map visitor avoiding `#[serde(untagged)]` buffering of large
    /// request `input` payloads into `serde::__private::de::Content`, while
    /// preserving the exact cancel (`{"cancel": id}` only) vs request wire
    /// protocol and error behavior.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FrameVisitor;
        impl<'de> serde::de::Visitor<'de> for FrameVisitor {
            type Value = StdioFrame;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a stdio request or cancel JSON object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut cancel: Option<Value> = None;
                let mut duplicate_cancel = false;
                let mut id: Option<StdioId> = None;
                let mut tool: Option<String> = None;
                let mut input: Option<Value> = None;
                let mut root: Option<Option<PathBuf>> = None;
                let mut progress: Option<bool> = None;
                let mut has_unknown = false;

                while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                    match key.as_ref() {
                        "cancel" => {
                            let val: Value = map.next_value()?;
                            if cancel.is_some() {
                                duplicate_cancel = true;
                            } else {
                                cancel = Some(val);
                            }
                        }
                        "id" => {
                            if id.is_some() {
                                return Err(serde::de::Error::duplicate_field("id"));
                            }
                            id = Some(map.next_value()?);
                        }
                        "tool" => {
                            if tool.is_some() {
                                return Err(serde::de::Error::duplicate_field("tool"));
                            }
                            tool = Some(map.next_value()?);
                        }
                        "input" => {
                            if input.is_some() {
                                return Err(serde::de::Error::duplicate_field("input"));
                            }
                            input = Some(map.next_value()?);
                        }
                        "root" => {
                            if root.is_some() {
                                return Err(serde::de::Error::duplicate_field("root"));
                            }
                            root = Some(map.next_value()?);
                        }
                        "progress" => {
                            if progress.is_some() {
                                return Err(serde::de::Error::duplicate_field("progress"));
                            }
                            progress = Some(map.next_value()?);
                        }
                        _ => {
                            let _ = map.next_value::<serde::de::IgnoredAny>()?;
                            has_unknown = true;
                        }
                    }
                }

                if let Some(cancel_val) = cancel
                    && id.is_none()
                    && tool.is_none()
                    && input.is_none()
                    && root.is_none()
                    && progress.is_none()
                    && !has_unknown
                {
                    if duplicate_cancel {
                        return Err(serde::de::Error::duplicate_field("cancel"));
                    }
                    let cancel_id = serde_json::from_value::<StdioId>(cancel_val)
                        .map_err(serde::de::Error::custom)?;
                    return Ok(StdioFrame::Cancel(StdioCancel { cancel: cancel_id }));
                }

                let id = id.ok_or_else(|| serde::de::Error::missing_field("id"))?;
                let tool = tool.ok_or_else(|| serde::de::Error::missing_field("tool"))?;
                let input = input.ok_or_else(|| serde::de::Error::missing_field("input"))?;
                Ok(StdioFrame::Request(StdioRequest {
                    id,
                    tool,
                    input,
                    root: root.flatten(),
                    progress: progress.unwrap_or(false),
                }))
            }
        }
        deserializer.deserialize_map(FrameVisitor)
    }
}

/// Streaming progress notification frame: omits `"exit"` to distinguish from
/// the final [`StdioReply`].
#[derive(Serialize)]
struct StdioProgress<'a> {
    id: &'a StdioId,
    progress: &'a str,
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
struct ProgressBacklog {
    lines: std::sync::Mutex<VecDeque<String>>,
    raised: Notify,
}

impl ProgressBacklog {
    fn push_note(&self, text: &str) {
        let mut pushed = false;
        let mut lines = self
            .lines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for raw in text.split('\n') {
            let trimmed = raw.trim_end_matches('\r');
            if trimmed.trim().is_empty() {
                continue;
            }
            if lines.len() >= PROGRESS_BACKLOG {
                lines.pop_front();
            }
            lines.push_back(octocode_io::notice::as_note(trimmed));
            pushed = true;
        }
        drop(lines);
        if pushed {
            self.raised.notify_one();
        }
    }

    fn drain_all(&self) -> Vec<String> {
        self.lines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain(..)
            .collect()
    }
}

/// Per-request cancellation handle tracked while a stdio request is queued or
/// running, bridging `{"cancel": id}` frames into both async waits and the
/// admitted [`ToolRuntime`] blocking execution context.
struct ActiveRequest {
    cancel: octocode_io::cancellation::Cancellation,
    admitted: std::sync::Mutex<Option<(Arc<ManagedRuntime>, String)>>,
}

impl ActiveRequest {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            cancel: octocode_io::cancellation::Cancellation::new(),
            admitted: std::sync::Mutex::new(None),
        })
    }

    fn trigger_cancel(&self) {
        self.cancel.cancel();
        let admitted = self
            .admitted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some((managed, req_id)) = admitted {
            managed.runtime.requests.cancel(&req_id);
        }
    }

    fn attach_runtime(&self, managed: Arc<ManagedRuntime>, req_id: String) {
        let mut slot = self
            .admitted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.cancel.is_cancelled() {
            managed.runtime.requests.cancel(&req_id);
        } else {
            *slot = Some((managed, req_id));
        }
    }
}

type ActiveRequests = Arc<std::sync::Mutex<HashMap<StdioId, Arc<ActiveRequest>>>>;

struct ActiveRequestGuard {
    active: ActiveRequests,
    id: StdioId,
    entry: Arc<ActiveRequest>,
}

impl Drop for ActiveRequestGuard {
    fn drop(&mut self) {
        let mut map = self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if map
            .get(&self.id)
            .is_some_and(|current| Arc::ptr_eq(current, &self.entry))
        {
            map.remove(&self.id);
        }
    }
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
    only_id: Option<StdioId>,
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
            only_id: None,
        })
    }

    fn holding_id(id: StdioId) -> Arc<Self> {
        Arc::new(Self {
            admitted: std::sync::atomic::AtomicUsize::new(0),
            in_flight: std::sync::atomic::AtomicUsize::new(0),
            peak_in_flight: std::sync::atomic::AtomicUsize::new(0),
            entered: Notify::new(),
            release: Notify::new(),
            hold: AtomicBool::new(true),
            only_id: Some(id),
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
    /// `self.process_cwd`) so equivalent directory spellings share one runtime
    /// and repointed symlinks always route to the current workspace.
    fn canonical_key(&self, root: &Option<PathBuf>) -> Option<PathBuf> {
        let Some(path) = root else {
            return self.process_cwd.clone();
        };
        let resolved = if path.is_relative() {
            match &self.process_cwd {
                Some(base) => base.join(path),
                None => path.clone(),
            }
        } else {
            path.clone()
        };
        Some(super::pool::same_dir_form(&resolved))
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
        // Fast-path: return a fresh warm lease without joining `KeyedFlight`
        // so concurrent warm requests never serialize on the same workspace.
        {
            let mut entries = self.entries.lock().await;
            if let Some(entry) = entries.get(&key)
                && entry.stamps.is_fresh()
                && let Some(lease) = entry.managed.try_lease()
            {
                return Ok(lease);
            }
        }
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

fn cancelled_reply(req: &StdioRequest, cwd: Option<&Path>) -> StdioReply {
    let printed = Printed::finish(
        &req.tool,
        Err(RuntimeError::cancelled()),
        true,
        &Value::Null,
        cwd,
    );
    StdioReply {
        id: Some(req.id.clone()),
        exit: printed.exit,
        stdout: printed.body,
        stderr: printed.error_text,
    }
}

async fn handle_request<W>(
    pool: &RuntimePool,
    req: StdioRequest,
    active_req: &ActiveRequest,
    writer: &Mutex<W>,
    pipe_break: &PipeBreak,
) -> StdioReply
where
    W: tokio::io::AsyncWrite + Unpin,
{
    let effective_cwd = req.root.as_deref().or(pool.process_cwd.as_deref());
    if active_req.cancel.is_cancelled() {
        return cancelled_reply(&req, effective_cwd);
    }
    let runtime = tokio::select! {
        biased;
        () = active_req.cancel.cancelled() => {
            return cancelled_reply(&req, effective_cwd);
        }
        leased = pool.lease_for(&req.root) => match leased {
            Ok(rt) => rt,
            Err(error) => {
                let printed = Printed::finish(&req.tool, Err(error), true, &Value::Null, effective_cwd);
                return StdioReply {
                    id: Some(req.id),
                    exit: printed.exit,
                    stdout: printed.body,
                    stderr: printed.error_text,
                };
            }
        }
    };
    let req_id = match &req.id {
        StdioId::Number(num) => format!("stdio-n-{num}"),
        StdioId::String(text) => format!("stdio-s-{text}"),
    };
    let admission = match runtime.admit(req_id.clone()) {
        Ok(admitted) => admitted.requiring_persistent_continuations(),
        Err(error) => {
            let printed = Printed::finish(&req.tool, Err(error), true, &Value::Null, effective_cwd);
            return StdioReply {
                id: Some(req.id),
                exit: printed.exit,
                stdout: printed.body,
                stderr: printed.error_text,
            };
        }
    };
    active_req.attach_runtime(Arc::clone(runtime.managed()), req_id);
    if active_req.cancel.is_cancelled() {
        return cancelled_reply(&req, effective_cwd);
    }
    #[cfg(test)]
    let gated = if let Some(gate) = &pool.admit_gate
        && gate.only_id.as_ref().is_none_or(|id| *id == req.id)
    {
        let cur = gate.in_flight.fetch_add(1, Ordering::AcqRel) + 1;
        gate.peak_in_flight.fetch_max(cur, Ordering::AcqRel);
        gate.admitted.fetch_add(1, Ordering::AcqRel);
        gate.entered.notify_waiters();
        let cancelled = loop {
            if active_req.cancel.is_cancelled() {
                break true;
            }
            let notified = gate.release.notified();
            if !gate.hold.load(Ordering::Acquire) {
                break false;
            }
            tokio::select! {
                biased;
                () = active_req.cancel.cancelled() => break true,
                () = notified => {}
            }
        };
        if cancelled {
            gate.in_flight.fetch_sub(1, Ordering::AcqRel);
            return cancelled_reply(&req, effective_cwd);
        }
        true
    } else {
        false
    };
    let result = if req.progress {
        let backlog = Arc::new(ProgressBacklog::default());
        let queue = Arc::clone(&backlog);
        let scope = octocode_io::notice::Scope::with_progress(move |line| {
            queue.push_note(line);
        });
        let call = scope.run(runtime.execute(admission, req.tool.clone(), req.input, Channel::Cli));
        tokio::pin!(call);
        let result = loop {
            if !pipe_break.is_broken() && !active_req.cancel.is_cancelled() {
                flush_progress_batch(writer, &req.id, &backlog, pipe_break).await;
            }
            tokio::select! {
                biased;
                result = &mut call => break result,
                () = backlog.raised.notified(), if !pipe_break.is_broken() && !active_req.cancel.is_cancelled() => {}
            }
        };
        if !pipe_break.is_broken() && !active_req.cancel.is_cancelled() {
            flush_progress_batch(writer, &req.id, &backlog, pipe_break).await;
        }
        result
    } else {
        runtime
            .execute(admission, req.tool.clone(), req.input, Channel::Cli)
            .await
    };
    #[cfg(test)]
    if gated && let Some(gate) = &pool.admit_gate {
        gate.in_flight.fetch_sub(1, Ordering::AcqRel);
    }
    let printed = Printed::finish(&req.tool, result, true, &Value::Null, effective_cwd);
    StdioReply {
        id: Some(req.id),
        exit: printed.exit,
        stdout: printed.body,
        stderr: printed.error_text,
    }
}

async fn write_raw_bytes<W>(writer: &Mutex<W>, bytes: &[u8], pipe_break: &PipeBreak)
where
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut out = writer.lock().await;
    if let Err(err) = out.write_all(bytes).await {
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

async fn flush_progress_batch<W>(
    writer: &Mutex<W>,
    id: &StdioId,
    backlog: &ProgressBacklog,
    pipe_break: &PipeBreak,
) where
    W: tokio::io::AsyncWrite + Unpin,
{
    let lines = backlog.drain_all();
    if lines.is_empty() {
        return;
    }
    let mut batch = Vec::with_capacity(lines.len().saturating_mul(64));
    for line in &lines {
        let frame = StdioProgress { id, progress: line };
        if serde_json::to_writer(&mut batch, &frame).is_ok() {
            batch.push(b'\n');
        }
    }
    if !batch.is_empty() {
        write_raw_bytes(writer, &batch, pipe_break).await;
    }
}

async fn write_frame<W, T>(writer: &Mutex<W>, frame: &T, pipe_break: &PipeBreak)
where
    W: tokio::io::AsyncWrite + Unpin,
    T: Serialize,
{
    let Ok(mut encoded) = serde_json::to_vec(frame) else {
        return;
    };
    encoded.push(b'\n');
    write_raw_bytes(writer, &encoded, pipe_break).await;
}

async fn write_reply<W>(writer: &Mutex<W>, reply: &StdioReply, pipe_break: &PipeBreak)
where
    W: tokio::io::AsyncWrite + Unpin,
{
    write_frame(writer, reply, pipe_break).await;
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
    let active_requests: ActiveRequests = Arc::new(std::sync::Mutex::new(HashMap::new()));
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

        let req = match serde_json::from_str::<StdioFrame>(line) {
            Ok(StdioFrame::Cancel(StdioCancel { cancel })) => {
                let entry = active_requests
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&cancel);
                if let Some(entry) = entry {
                    entry.trigger_cancel();
                }
                continue;
            }
            Ok(StdioFrame::Request(req)) => req,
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

        let active_req = ActiveRequest::new();
        active_requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(req.id.clone(), Arc::clone(&active_req));
        let active_guard = ActiveRequestGuard {
            active: Arc::clone(&active_requests),
            id: req.id.clone(),
            entry: Arc::clone(&active_req),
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
            let _active_guard = active_guard;
            let permit = tokio::select! {
                biased;
                () = active_req.cancel.cancelled() => None,
                permit = slots_ref.acquire_owned() => match permit {
                    Ok(permit) => Some(permit),
                    Err(_) => return,
                },
            };
            let reply = match permit {
                Some(permit) => {
                    let reply =
                        handle_request(&pool_ref, req, &active_req, &writer_ref, &pipe_ref).await;
                    drop(permit);
                    reply
                }
                None => {
                    let effective_cwd = req.root.as_deref().or(pool_ref.process_cwd.as_deref());
                    cancelled_reply(&req, effective_cwd)
                }
            };
            write_reply(&writer_ref, &reply, &pipe_ref).await;
        });

        #[cfg(test)]
        if let Some(obs) = &task_len {
            obs.store(tasks.len(), Ordering::Release);
        }
    }

    let cancel_all_active = |active: &ActiveRequests| {
        let entries: Vec<_> = active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain()
            .map(|(_, entry)| entry)
            .collect();
        for entry in entries {
            entry.trigger_cancel();
        }
    };

    if pipe_break.is_broken() {
        cancel_all_active(&active_requests);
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
                cancel_all_active(&active_requests);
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
