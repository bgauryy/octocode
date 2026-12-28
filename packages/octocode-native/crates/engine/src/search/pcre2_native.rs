//! Safe, bounded native wrapper over `pcre2-sys` (`libpcre2-8`).
//!
//! Replaces `grep-pcre2` so every PCRE2 match runs with explicit native
//! execution limits (`match_limit`, `depth_limit`, `heap_limit`, and a 1 MiB
//! JIT stack) plus a lock-free `PCRE2_AUTO_CALLOUT` cancellation hook that
//! aborts runaway backtracking inline without detached worker threads.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::fmt;
use std::ptr::{self, NonNull};
use std::slice;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use grep_matcher::{Captures, Match, Matcher};

/// Fast-tier PCRE2 `match_limit` used when running `fast_code` (compiled
/// without `PCRE2_AUTO_CALLOUT`). Patterns that stay within this bound run at
/// full native JIT speed with zero callout overhead; patterns that exceed it
/// transparently promote to lazily-compiled `callout_code` under the full
/// [`PCRE2_MATCH_LIMIT`] and lock-free cancellation callout.
pub(crate) const FAST_MATCH_LIMIT: u32 = 50_000;

/// Tighter fast-tier `match_limit` when a cumulative [`CalloutBudget`] is
/// attached, keeping worst-case un-callout work strictly bounded.
const BUDGETED_FAST_MATCH_LIMIT: u32 = 1_024;

/// Maximum number of `fast_code` calls per matcher while a [`CalloutBudget`]
/// is active before routing subsequent matches to `callout_code` so multi-match
/// scans can never multiply un-callout backtracking past the budget.
const BUDGETED_FAST_CALL_CAP: u64 = 64;

/// Maximum subject length executed on `fast_code` when a cancellation, window
/// deadline, or budget probe is active; larger subjects (e.g. minified bundles
/// or huge single-line logs) run on `callout_code` so possessive/UCP scans
/// stay promptly interruptible.
const FAST_TIER_MAX_SUBJECT_BYTES: usize = 8 * 1024;

/// Monotonic identifier assigned to each compiled [`Pcre2Matcher`] for
/// lock-free thread-local scratch reuse.
static NEXT_MATCHER_ID: AtomicU64 = AtomicU64::new(1);

/// Maximum number of per-matcher scratch contexts retained on each worker
/// thread before evicting the oldest entry.
const THREAD_SCRATCH_CAP: usize = 8;

/// Cap on PCRE2's JIT stack (1 MiB). Applied to every PCRE2 match context
/// whose pattern compiled with JIT.
pub(crate) const PCRE2_MAX_JIT_STACK_BYTES: usize = 1 << 20;

/// Default PCRE2 `match_limit` (maximum internal match/backtrack steps per
/// `pcre2_match_8` call). Generous for real-world repository regexes while
/// fast-failing catastrophic backtracking such as `(a+)+$`.
pub(crate) const PCRE2_MATCH_LIMIT: u32 = 1_000_000;

/// Default PCRE2 `depth_limit` (maximum nested backtracking / recursion depth).
pub(crate) const PCRE2_DEPTH_LIMIT: u32 = 1_024;

/// Default PCRE2 `heap_limit` in KiB (`16_384` KiB = 16 MiB) for interpreter
/// backtracking heap frames.
pub(crate) const PCRE2_HEAP_LIMIT_KIB: u32 = 16_384;

/// Stride between cancellation checks inside `cancel_callout` (1,024 callouts).
const CALLOUT_CHECK_STRIDE: u32 = 1_024;
const CALLOUT_CHECK_MASK: u32 = CALLOUT_CHECK_STRIDE - 1;

/// Initial JIT stack allocation passed to `pcre2_jit_stack_create_8` (32 KiB,
/// matching PCRE2's default start size before growing up to `max_jit_stack_bytes`).
const JIT_STACK_START_BYTES: usize = 32 * 1024;

/// Distinct message emitted when a PCRE2 match aborts via the cancellation
/// callout so `text_search` recognizes a halted match without recording a
/// per-file pattern error.
pub(crate) const PCRE2_CANCELLED_MESSAGE: &str = "PCRE2: match cancelled";

/// Non-empty static sentinel slice passed with length 0 when matching or
/// compiling an empty slice, avoiding any potential PCRE2 dereference of a
/// dangling/empty pointer.
static EMPTY_SENTINEL: &[u8] = &[0];

/// Opaque 8-bit PCRE2 callout block. Our cancellation callback never inspects
/// the block's fields — only its user `callout_data` pointer.
#[repr(C)]
struct Pcre2CalloutBlock8 {
    _unused: [u8; 0],
}

type Pcre2CalloutFn8 =
    Option<unsafe extern "C" fn(block: *mut Pcre2CalloutBlock8, data: *mut c_void) -> c_int>;

// `pcre2-sys` 0.2.10 links `pcre2_set_callout_8` in `libpcre2.a` / `libpcre2-8`
// (see upstream `pcre2_context.c`) but omitted it from its generated bindings.
unsafe extern "C" {
    fn pcre2_set_callout_8(
        mcontext: *mut pcre2_sys::pcre2_match_context_8,
        callout: Pcre2CalloutFn8,
        callout_data: *mut c_void,
    ) -> c_int;
}

/// Native execution limits installed on every `pcre2_match_context_8`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pcre2Limits {
    pub(crate) match_limit: u32,
    pub(crate) depth_limit: u32,
    pub(crate) heap_limit_kib: u32,
    pub(crate) max_jit_stack_bytes: usize,
}

impl Default for Pcre2Limits {
    fn default() -> Self {
        Self {
            match_limit: PCRE2_MATCH_LIMIT,
            depth_limit: PCRE2_DEPTH_LIMIT,
            heap_limit_kib: PCRE2_HEAP_LIMIT_KIB,
            max_jit_stack_bytes: PCRE2_MAX_JIT_STACK_BYTES,
        }
    }
}

/// Classification of a native PCRE2 error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pcre2ErrorKind {
    Compile,
    Limit,
    Cancelled,
    Match,
    Option,
    Info,
    Allocation,
}

/// Error returned by compiling or executing a native PCRE2 pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pcre2Error {
    kind: Pcre2ErrorKind,
    code: c_int,
    offset: Option<usize>,
    detail: Option<&'static str>,
}

impl Pcre2Error {
    fn compile(code: c_int, offset: usize) -> Self {
        Self {
            kind: Pcre2ErrorKind::Compile,
            code,
            offset: Some(offset),
            detail: None,
        }
    }

    fn limit(code: c_int) -> Self {
        Self {
            kind: Pcre2ErrorKind::Limit,
            code,
            offset: None,
            detail: None,
        }
    }

    pub(crate) fn cancelled() -> Self {
        Self {
            kind: Pcre2ErrorKind::Cancelled,
            code: pcre2_sys::PCRE2_ERROR_CALLOUT,
            offset: None,
            detail: None,
        }
    }

    fn matching(code: c_int) -> Self {
        Self {
            kind: Pcre2ErrorKind::Match,
            code,
            offset: None,
            detail: None,
        }
    }

    fn option(code: c_int) -> Self {
        Self {
            kind: Pcre2ErrorKind::Option,
            code,
            offset: None,
            detail: None,
        }
    }

    fn info(code: c_int) -> Self {
        Self {
            kind: Pcre2ErrorKind::Info,
            code,
            offset: None,
            detail: None,
        }
    }

    fn allocation(detail: &'static str) -> Self {
        Self {
            kind: Pcre2ErrorKind::Allocation,
            code: pcre2_sys::PCRE2_ERROR_NOMEMORY,
            offset: None,
            detail: Some(detail),
        }
    }

    pub(crate) fn kind(&self) -> Pcre2ErrorKind {
        self.kind
    }

    #[cfg(test)]
    pub(crate) fn code(&self) -> c_int {
        self.code
    }
}

impl fmt::Display for Pcre2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            Pcre2ErrorKind::Cancelled => f.write_str(PCRE2_CANCELLED_MESSAGE),
            Pcre2ErrorKind::Allocation => {
                let detail = self.detail.unwrap_or("allocation failed");
                write!(f, "PCRE2: {detail}")
            }
            Pcre2ErrorKind::Compile => {
                let msg = format_pcre2_code(self.code);
                match self.offset {
                    Some(offset) => {
                        write!(
                            f,
                            "PCRE2: error compiling pattern at offset {offset}: {msg}"
                        )
                    }
                    None => write!(f, "PCRE2: error compiling pattern: {msg}"),
                }
            }
            Pcre2ErrorKind::Limit | Pcre2ErrorKind::Match => {
                write!(f, "PCRE2: error matching: {}", format_pcre2_code(self.code))
            }
            Pcre2ErrorKind::Option => {
                write!(
                    f,
                    "PCRE2: error setting option: {}",
                    format_pcre2_code(self.code)
                )
            }
            Pcre2ErrorKind::Info => {
                write!(
                    f,
                    "PCRE2: error getting info: {}",
                    format_pcre2_code(self.code)
                )
            }
        }
    }
}

impl std::error::Error for Pcre2Error {}

/// Whether `error` is a stringified `grep-searcher` / `CollectSink` I/O error
/// produced by a PCRE2 cancellation callout.
pub(crate) fn is_cancelled_io_error(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::Other && error.to_string() == PCRE2_CANCELLED_MESSAGE
}

fn format_pcre2_code(code: c_int) -> String {
    let mut buf = [0u8; 240];
    // SAFETY: `buf` is a valid writable stack buffer of `buf.len()` bytes;
    // PCRE2 writes at most `buf.len() - 1` bytes plus a NUL terminator and
    // returns the written length or a negative error code.
    let rc = unsafe { pcre2_sys::pcre2_get_error_message_8(code, buf.as_mut_ptr(), buf.len()) };
    if let Ok(len) = usize::try_from(rc) {
        let len = len.min(buf.len());
        return String::from_utf8_lossy(&buf[..len]).into_owned();
    }
    format!("PCRE2 error code {code}")
}

/// Optional monotonic window deadline polled inside the PCRE2 callout once at
/// least one file has committed (`can_pause` is true).
#[derive(Clone, Copy)]
pub(crate) struct WindowDeadline<'a> {
    pub(crate) ends: Instant,
    pub(crate) can_pause: &'a AtomicBool,
    pub(crate) deadline_hit: &'a AtomicBool,
}

/// Cumulative callout budget across multiple `pcre2_match_8` calls in one
/// scan so multi-match backtracking patterns cannot bypass the per-match
/// `PCRE2_MATCH_LIMIT`.
#[derive(Clone, Copy)]
pub(crate) struct CalloutBudget<'a> {
    pub(crate) used: &'a AtomicU64,
    pub(crate) limit: u64,
    pub(crate) exceeded: &'a AtomicBool,
}

/// Borrowed lock-free cancellation probe passed into PCRE2 matching.
#[derive(Clone, Copy, Default)]
pub(crate) struct CancelProbe<'a> {
    pub(crate) stop: Option<&'a AtomicBool>,
    pub(crate) cancelled_flag: Option<&'a AtomicBool>,
    pub(crate) cancelled: Option<&'a (dyn Fn() -> bool + Sync)>,
    pub(crate) window_deadline: Option<WindowDeadline<'a>>,
    pub(crate) callout_budget: Option<CalloutBudget<'a>>,
}

impl CancelProbe<'_> {
    fn is_active(&self) -> bool {
        self.stop.is_some()
            || self.cancelled.is_some()
            || self.window_deadline.is_some()
            || self.callout_budget.is_some()
    }

    fn budget_exceeded(&self) -> bool {
        self.callout_budget
            .is_some_and(|budget| budget.exceeded.load(Ordering::Acquire))
    }

    fn should_bypass_fast_for_budget(&self) -> bool {
        self.callout_budget.is_some_and(|budget| {
            budget.exceeded.load(Ordering::Relaxed)
                || budget.limit < u64::from(BUDGETED_FAST_MATCH_LIMIT).saturating_mul(4)
                || budget.used.load(Ordering::Relaxed) > budget.limit / 4
        })
    }

    fn charge_budget(&self, cost: u64) -> bool {
        let Some(budget) = self.callout_budget else {
            return false;
        };
        if budget.exceeded.load(Ordering::Relaxed) {
            return true;
        }
        let total = budget
            .used
            .fetch_add(cost, Ordering::Relaxed)
            .saturating_add(cost);
        if total > budget.limit {
            budget.exceeded.store(true, Ordering::Release);
            true
        } else {
            false
        }
    }

    fn poll_aborted(&self) -> bool {
        if self.stop.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return true;
        }
        if let Some(check) = self.cancelled {
            let tripped =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(check)).unwrap_or(true);
            if tripped {
                if let Some(flag) = self.cancelled_flag {
                    flag.store(true, Ordering::Relaxed);
                }
                if let Some(flag) = self.stop {
                    flag.store(true, Ordering::Relaxed);
                }
                return true;
            }
        }
        if let Some(wd) = self.window_deadline
            && wd.can_pause.load(Ordering::Acquire)
            && Instant::now() >= wd.ends
        {
            wd.deadline_hit.store(true, Ordering::Release);
            if let Some(flag) = self.stop {
                flag.store(true, Ordering::Release);
            }
            return true;
        }
        self.budget_exceeded()
    }
}

/// Stack-allocated state pointed to by PCRE2's `callout_data` for the duration
/// of one `pcre2_match_8` call.
struct CalloutState<'a> {
    ticks: u32,
    probe: CancelProbe<'a>,
}

/// PCRE2 C callout invoked on every auto-callout point in both interpreter and
/// JIT paths. Returns `0` to continue or `PCRE2_ERROR_CALLOUT` (`-37`) to
/// abort matching immediately.
unsafe extern "C" fn cancel_callout(_block: *mut Pcre2CalloutBlock8, data: *mut c_void) -> c_int {
    if data.is_null() {
        return 0;
    }
    // SAFETY: `CalloutGuard::install` sets `callout_data` to a valid,
    // exclusively-owned stack `CalloutState` for the exact lifetime of one
    // synchronous `pcre2_match_8` call on this thread, and clears the callout
    // in `Drop` before `CalloutState` leaves scope. PCRE2 never invokes the
    // callout concurrently or re-entrantly for the same match context.
    let state = unsafe { &mut *data.cast::<CalloutState<'_>>() };
    let tick = state.ticks;
    state.ticks = tick.wrapping_add(1);
    if (tick & CALLOUT_CHECK_MASK) != 0 {
        return 0;
    }
    let cost = if tick == 0 {
        1
    } else {
        u64::from(CALLOUT_CHECK_STRIDE)
    };
    if state.probe.charge_budget(cost) || state.probe.poll_aborted() {
        pcre2_sys::PCRE2_ERROR_CALLOUT
    } else {
        0
    }
}

/// RAII wrapper for `pcre2_compile_context_8`.
struct CompileContext(NonNull<pcre2_sys::pcre2_compile_context_8>);

// SAFETY: A PCRE2 compile context has no thread affinity and is never mutated
// once owned by an immutable compiled `Code`.
unsafe impl Send for CompileContext {}
// SAFETY: Shared references to `CompileContext` expose no interior mutability.
unsafe impl Sync for CompileContext {}

impl Drop for CompileContext {
    fn drop(&mut self) {
        // SAFETY: `self.0` was returned by `pcre2_compile_context_create_8`
        // and is uniquely owned by `self`.
        unsafe { pcre2_sys::pcre2_compile_context_free_8(self.0.as_ptr()) };
    }
}

impl CompileContext {
    fn new() -> Result<Self, Pcre2Error> {
        // SAFETY: Passing NULL requests PCRE2's default general allocator.
        let raw = unsafe { pcre2_sys::pcre2_compile_context_create_8(ptr::null_mut()) };
        NonNull::new(raw)
            .map(Self)
            .ok_or_else(|| Pcre2Error::allocation("failed to allocate PCRE2 compile context"))
    }

    fn set_newline(&mut self, value: u32) -> Result<(), Pcre2Error> {
        // SAFETY: `self.0` is a valid, exclusively-owned compile context.
        let rc = unsafe { pcre2_sys::pcre2_set_newline_8(self.0.as_ptr(), value) };
        if rc == 0 {
            Ok(())
        } else {
            Err(Pcre2Error::option(rc))
        }
    }

    fn as_mut_ptr(&mut self) -> *mut pcre2_sys::pcre2_compile_context_8 {
        self.0.as_ptr()
    }
}

/// RAII wrapper for an immutable compiled `pcre2_code_8`.
struct Code {
    raw: NonNull<pcre2_sys::pcre2_code_8>,
    compiled_jit: bool,
    utf: bool,
    crlf: bool,
    // Kept alive until after `pcre2_code_free_8` runs in `Drop::drop`.
    _compile_ctx: CompileContext,
}

// SAFETY: PCRE2 guarantees compiled `pcre2_code_8` objects are immutable and
// safe to send across threads once compilation (including optional JIT
// compilation) completes. We only call `pcre2_jit_compile_8` via `&mut self`
// during construction before sharing behind `Arc<Code>`.
unsafe impl Send for Code {}
// SAFETY: PCRE2 explicitly supports concurrent `pcre2_match_8` calls against
// the same immutable `pcre2_code_8` from multiple threads provided each thread
// uses its own `pcre2_match_data_8` and `pcre2_match_context_8`.
unsafe impl Sync for Code {}

impl Drop for Code {
    fn drop(&mut self) {
        // SAFETY: `self.raw` was allocated by `pcre2_compile_8`, is uniquely
        // owned by `self`, and `Drop::drop` runs before `_compile_ctx` drops.
        unsafe { pcre2_sys::pcre2_code_free_8(self.raw.as_ptr()) };
    }
}

impl Code {
    fn compile(
        pattern: &str,
        options: u32,
        crlf: bool,
        mut ctx: CompileContext,
    ) -> Result<Self, Pcre2Error> {
        let mut error_code: c_int = 0;
        let mut error_offset: usize = 0;
        let (ptr, len) = if pattern.is_empty() {
            (EMPTY_SENTINEL.as_ptr(), 0)
        } else {
            (pattern.as_ptr(), pattern.len())
        };
        // SAFETY: `ptr` is valid for `len` bytes, `error_code` and
        // `error_offset` are valid writable out-pointers, and `ctx` is a valid
        // compile context.
        let raw = unsafe {
            pcre2_sys::pcre2_compile_8(
                ptr,
                len,
                options,
                &mut error_code,
                &mut error_offset,
                ctx.as_mut_ptr(),
            )
        };
        match NonNull::new(raw) {
            Some(raw) => Ok(Self {
                raw,
                compiled_jit: false,
                utf: (options & pcre2_sys::PCRE2_UTF) != 0,
                crlf,
                _compile_ctx: ctx,
            }),
            None => Err(Pcre2Error::compile(error_code, error_offset)),
        }
    }

    fn try_jit_compile(&mut self) {
        // SAFETY: `self.raw` is uniquely owned (`&mut self`) and not yet shared
        // across threads. On unsupported architectures or patterns PCRE2
        // returns a negative code and leaves interpreter matching intact.
        let rc = unsafe {
            pcre2_sys::pcre2_jit_compile_8(self.raw.as_ptr(), pcre2_sys::PCRE2_JIT_COMPLETE)
        };
        if rc == 0 {
            self.compiled_jit = true;
        }
    }

    fn as_ptr(&self) -> *const pcre2_sys::pcre2_code_8 {
        self.raw.as_ptr()
    }

    fn capture_count(&self) -> Result<usize, Pcre2Error> {
        let mut count: u32 = 0;
        // SAFETY: `PCRE2_INFO_CAPTURECOUNT` writes a `u32` into the provided
        // out-pointer for a valid compiled `pcre2_code_8`.
        let rc = unsafe {
            pcre2_sys::pcre2_pattern_info_8(
                self.as_ptr(),
                pcre2_sys::PCRE2_INFO_CAPTURECOUNT,
                ptr::from_mut(&mut count).cast::<c_void>(),
            )
        };
        if rc != 0 {
            return Err(Pcre2Error::info(rc));
        }
        usize::try_from(count)
            .ok()
            .and_then(|c| c.checked_add(1))
            .ok_or_else(|| Pcre2Error::info(pcre2_sys::PCRE2_ERROR_NOMEMORY))
    }

    fn name_count(&self) -> Result<usize, Pcre2Error> {
        let mut count: u32 = 0;
        // SAFETY: `PCRE2_INFO_NAMECOUNT` writes a `u32` into `count`.
        let rc = unsafe {
            pcre2_sys::pcre2_pattern_info_8(
                self.as_ptr(),
                pcre2_sys::PCRE2_INFO_NAMECOUNT,
                ptr::from_mut(&mut count).cast::<c_void>(),
            )
        };
        if rc != 0 {
            return Err(Pcre2Error::info(rc));
        }
        usize::try_from(count).map_err(|_| Pcre2Error::info(pcre2_sys::PCRE2_ERROR_NOMEMORY))
    }

    fn name_entry_size(&self) -> Result<usize, Pcre2Error> {
        let mut size: u32 = 0;
        // SAFETY: `PCRE2_INFO_NAMEENTRYSIZE` writes a `u32` into `size`.
        let rc = unsafe {
            pcre2_sys::pcre2_pattern_info_8(
                self.as_ptr(),
                pcre2_sys::PCRE2_INFO_NAMEENTRYSIZE,
                ptr::from_mut(&mut size).cast::<c_void>(),
            )
        };
        if rc != 0 {
            return Err(Pcre2Error::info(rc));
        }
        usize::try_from(size).map_err(|_| Pcre2Error::info(pcre2_sys::PCRE2_ERROR_NOMEMORY))
    }

    fn raw_name_table(&self) -> Result<*const u8, Pcre2Error> {
        let mut table: *const u8 = ptr::null();
        // SAFETY: `PCRE2_INFO_NAMETABLE` writes a `PCRE2_SPTR8` (`*const u8`)
        // pointing into the compiled code's immutable name table.
        let rc = unsafe {
            pcre2_sys::pcre2_pattern_info_8(
                self.as_ptr(),
                pcre2_sys::PCRE2_INFO_NAMETABLE,
                ptr::from_mut(&mut table).cast::<c_void>(),
            )
        };
        if rc != 0 {
            return Err(Pcre2Error::info(rc));
        }
        Ok(table)
    }

    fn capture_name_map(&self) -> Result<HashMap<String, usize>, Pcre2Error> {
        let name_count = self.name_count()?;
        let mut map = HashMap::new();
        if name_count == 0 {
            return Ok(map);
        }
        let entry_size = self.name_entry_size()?;
        if entry_size < 3 {
            return Ok(map);
        }
        let table_len = name_count
            .checked_mul(entry_size)
            .ok_or_else(|| Pcre2Error::info(pcre2_sys::PCRE2_ERROR_NOMEMORY))?;
        let table_ptr = self.raw_name_table()?;
        if table_ptr.is_null() {
            return Ok(map);
        }
        // SAFETY: PCRE2 guarantees the non-null `PCRE2_INFO_NAMETABLE` pointer
        // addresses an immutable table of `name_count * entry_size` bytes
        // valid for the lifetime of `self`.
        let table = unsafe { slice::from_raw_parts(table_ptr, table_len) };
        for entry in table.chunks_exact(entry_size) {
            let index = (usize::from(entry[0]) << 8) | usize::from(entry[1]);
            let raw_name = &entry[2..];
            let nul_at = raw_name
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(raw_name.len());
            let name = String::from_utf8_lossy(&raw_name[..nul_at]).into_owned();
            map.insert(name, index);
        }
        Ok(map)
    }
}

/// RAII wrapper for a bounded `pcre2_jit_stack_8`.
struct JitStack(NonNull<pcre2_sys::pcre2_jit_stack_8>);

// SAFETY: A PCRE2 JIT stack has no OS thread affinity; only concurrent use by
// multiple threads is disallowed, which unique ownership (`Send`, not `Sync`)
// enforces statically.
unsafe impl Send for JitStack {}

impl Drop for JitStack {
    fn drop(&mut self) {
        // SAFETY: `self.0` was created by `pcre2_jit_stack_create_8` and is
        // freed only after any `MatchContext` referencing it has been freed.
        unsafe { pcre2_sys::pcre2_jit_stack_free_8(self.0.as_ptr()) };
    }
}

impl JitStack {
    fn new(max_bytes: usize) -> Result<Self, Pcre2Error> {
        let start = max_bytes.min(JIT_STACK_START_BYTES);
        // SAFETY: Passing NULL selects PCRE2's default allocator.
        let raw = unsafe { pcre2_sys::pcre2_jit_stack_create_8(start, max_bytes, ptr::null_mut()) };
        NonNull::new(raw)
            .map(Self)
            .ok_or_else(|| Pcre2Error::allocation("failed to allocate PCRE2 JIT stack"))
    }

    fn as_ptr(&self) -> *mut pcre2_sys::pcre2_jit_stack_8 {
        self.0.as_ptr()
    }
}

/// RAII wrapper for `pcre2_match_context_8` carrying native execution limits
/// and an optional bounded JIT stack.
struct MatchContext {
    raw: NonNull<pcre2_sys::pcre2_match_context_8>,
    // Dropped *after* `Drop::drop` frees `self.raw`, so the match context
    // never holds a dangling pointer to the JIT stack during teardown.
    _jit_stack: Option<JitStack>,
}

// SAFETY: A `pcre2_match_context_8` has no thread affinity and is only mutated
// via `&mut self` (never shared across threads concurrently).
unsafe impl Send for MatchContext {}

impl Drop for MatchContext {
    fn drop(&mut self) {
        // SAFETY: `self.raw` was created by `pcre2_match_context_create_8` and
        // is uniquely owned by `self`. Runs before `_jit_stack` is dropped.
        unsafe { pcre2_sys::pcre2_match_context_free_8(self.raw.as_ptr()) };
    }
}

impl MatchContext {
    fn new(limits: Pcre2Limits, compiled_jit: bool) -> Result<Self, Pcre2Error> {
        // SAFETY: Passing NULL uses PCRE2's default general context.
        let raw = unsafe { pcre2_sys::pcre2_match_context_create_8(ptr::null_mut()) };
        let raw = NonNull::new(raw)
            .ok_or_else(|| Pcre2Error::allocation("failed to allocate PCRE2 match context"))?;
        let mut ctx = Self {
            raw,
            _jit_stack: None,
        };
        // SAFETY: `ctx.raw` is a valid, uniquely-owned `pcre2_match_context_8`.
        let rc =
            unsafe { pcre2_sys::pcre2_set_match_limit_8(ctx.raw.as_ptr(), limits.match_limit) };
        if rc != 0 {
            return Err(Pcre2Error::option(rc));
        }
        // SAFETY: `ctx.raw` is a valid, uniquely-owned `pcre2_match_context_8`.
        let rc =
            unsafe { pcre2_sys::pcre2_set_depth_limit_8(ctx.raw.as_ptr(), limits.depth_limit) };
        if rc != 0 {
            return Err(Pcre2Error::option(rc));
        }
        // SAFETY: `ctx.raw` is a valid, uniquely-owned `pcre2_match_context_8`.
        let rc =
            unsafe { pcre2_sys::pcre2_set_heap_limit_8(ctx.raw.as_ptr(), limits.heap_limit_kib) };
        if rc != 0 {
            return Err(Pcre2Error::option(rc));
        }
        if compiled_jit && limits.max_jit_stack_bytes > 0 {
            let stack = JitStack::new(limits.max_jit_stack_bytes)?;
            // SAFETY: `ctx.raw` is valid and `stack` is stored in
            // `ctx._jit_stack`, outliving `ctx.raw` until after
            // `pcre2_match_context_free_8` runs in `Drop::drop`.
            unsafe {
                pcre2_sys::pcre2_jit_stack_assign_8(
                    ctx.raw.as_ptr(),
                    None,
                    stack.as_ptr().cast::<c_void>(),
                );
            }
            ctx._jit_stack = Some(stack);
        }
        Ok(ctx)
    }

    fn as_mut_ptr(&mut self) -> *mut pcre2_sys::pcre2_match_context_8 {
        self.raw.as_ptr()
    }
}

/// RAII guard that registers `cancel_callout` on a `MatchContext` and
/// unconditionally clears it on drop (including unwinds) so `MatchContext`
/// never retains a pointer to stack-allocated `CalloutState`.
struct CalloutGuard<'ctx> {
    ctx: &'ctx mut MatchContext,
    installed: bool,
}

impl<'ctx> CalloutGuard<'ctx> {
    /// Install `cancel_callout` pointing at `state` if `state.probe` is active.
    ///
    /// # Safety
    /// `state` must remain pinned and valid at its address until this guard is
    /// dropped, and must not be accessed concurrently while the match runs.
    unsafe fn install(
        ctx: &'ctx mut MatchContext,
        state: *mut CalloutState<'_>,
        active: bool,
    ) -> Result<Self, Pcre2Error> {
        if active {
            // SAFETY: `ctx` is uniquely borrowed and `state` is guaranteed by
            // caller to outlive this `CalloutGuard`, which clears the pointer
            // in `Drop`.
            let rc = unsafe {
                pcre2_set_callout_8(
                    ctx.as_mut_ptr(),
                    Some(cancel_callout),
                    state.cast::<c_void>(),
                )
            };
            if rc != 0 {
                return Err(Pcre2Error::option(rc));
            }
        }
        Ok(Self {
            ctx,
            installed: active,
        })
    }

    fn ctx_ptr(&mut self) -> *mut pcre2_sys::pcre2_match_context_8 {
        self.ctx.as_mut_ptr()
    }
}

impl Drop for CalloutGuard<'_> {
    fn drop(&mut self) {
        if self.installed {
            // SAFETY: `self.ctx` is a valid, uniquely-borrowed match context;
            // passing `None` and NULL detaches the callout before `CalloutState`
            // goes out of scope.
            unsafe {
                pcre2_set_callout_8(self.ctx.as_mut_ptr(), None, ptr::null_mut());
            }
        }
    }
}

/// RAII wrapper for `pcre2_match_data_8` and its ovector slice metadata.
struct MatchData {
    raw: NonNull<pcre2_sys::pcre2_match_data_8>,
    ovector_ptr: NonNull<usize>,
    ovector_len: usize,
}

// SAFETY: A `pcre2_match_data_8` has no thread affinity and is mutated only
// via `&mut self`.
unsafe impl Send for MatchData {}
// SAFETY: Shared `&self` access only reads `ovector()` when no `&mut self`
// match is executing, which Rust's borrow checker enforces statically.
unsafe impl Sync for MatchData {}

impl Drop for MatchData {
    fn drop(&mut self) {
        // SAFETY: `self.raw` was allocated by
        // `pcre2_match_data_create_from_pattern_8` and is uniquely owned.
        unsafe { pcre2_sys::pcre2_match_data_free_8(self.raw.as_ptr()) };
    }
}

impl MatchData {
    fn from_code(code: &Code) -> Result<Self, Pcre2Error> {
        // SAFETY: `code.as_ptr()` is a valid compiled pattern; NULL selects
        // PCRE2's default allocator.
        let raw = unsafe {
            pcre2_sys::pcre2_match_data_create_from_pattern_8(code.as_ptr(), ptr::null_mut())
        };
        let raw = NonNull::new(raw)
            .ok_or_else(|| Pcre2Error::allocation("failed to allocate PCRE2 match data"))?;
        // SAFETY: `raw` is a valid newly-created `pcre2_match_data_8`.
        let ovector_ptr = unsafe { pcre2_sys::pcre2_get_ovector_pointer_8(raw.as_ptr()) };
        let Some(ovector_ptr) = NonNull::new(ovector_ptr) else {
            // SAFETY: Free `raw` before returning an error so nothing leaks.
            unsafe { pcre2_sys::pcre2_match_data_free_8(raw.as_ptr()) };
            return Err(Pcre2Error::allocation("PCRE2 returned NULL ovector"));
        };
        // SAFETY: `raw` is a valid `pcre2_match_data_8`.
        let pairs = unsafe { pcre2_sys::pcre2_get_ovector_count_8(raw.as_ptr()) };
        let Some(ovector_len) = usize::try_from(pairs).ok().and_then(|n| n.checked_mul(2)) else {
            // SAFETY: Free `raw` before returning an error so nothing leaks.
            unsafe { pcre2_sys::pcre2_match_data_free_8(raw.as_ptr()) };
            return Err(Pcre2Error::allocation("PCRE2 ovector size overflow"));
        };
        for i in 0..ovector_len {
            // SAFETY: `ovector_ptr` points to `ovector_len` writable `usize`
            // slots owned by `raw`. PCRE2 allocates match data with
            // uninitialized `malloc`, so we initialize every slot to
            // `PCRE2_UNSET` via raw `ptr::write` before any `&[usize]` slice
            // is ever formed.
            unsafe {
                ptr::write(ovector_ptr.as_ptr().add(i), pcre2_sys::PCRE2_UNSET);
            }
        }
        Ok(Self {
            raw,
            ovector_ptr,
            ovector_len,
        })
    }

    fn as_mut_ptr(&mut self) -> *mut pcre2_sys::pcre2_match_data_8 {
        self.raw.as_ptr()
    }

    fn pair_count(&self) -> usize {
        self.ovector_len / 2
    }

    fn reset_ovector(&mut self) {
        for i in 0..self.ovector_len {
            // SAFETY: `self.ovector_ptr` is uniquely borrowed (`&mut self`) and
            // valid for `self.ovector_len` writable `usize` elements.
            unsafe {
                ptr::write(self.ovector_ptr.as_ptr().add(i), pcre2_sys::PCRE2_UNSET);
            }
        }
    }

    fn ovector(&self) -> &[usize] {
        // SAFETY: `ovector_ptr` was returned by `pcre2_get_ovector_pointer_8`
        // for `self.raw` with `ovector_len = 2 * ovector_count` slots, and
        // every slot was initialized to `PCRE2_UNSET` in `from_code` (and only
        // overwritten with initialized `usize` offsets by PCRE2 or
        // `reset_ovector`), valid for the lifetime of `self`.
        unsafe { slice::from_raw_parts(self.ovector_ptr.as_ptr(), self.ovector_len) }
    }
}

/// Normalize `start` past UTF-8 continuation bytes (`0x80..=0xBF`) under
/// `PCRE2_UTF | PCRE2_MATCH_INVALID_UTF` so JIT matches PCRE2's interpreter
/// identically.
#[inline]
fn normalize_start(code: &Code, subject: &[u8], mut start: usize) -> usize {
    if code.utf {
        while start < subject.len() && (subject[start] & 0xC0) == 0x80 {
            start += 1;
        }
    }
    start
}

/// Map a raw `pcre2_match_8` return code into our typed result.
#[inline]
fn classify_match_rc(rc: c_int, probe: CancelProbe<'_>) -> Result<bool, Pcre2Error> {
    if rc == pcre2_sys::PCRE2_ERROR_NOMATCH {
        Ok(false)
    } else if rc > 0 {
        Ok(true)
    } else if rc == 0 {
        Err(Pcre2Error::matching(pcre2_sys::PCRE2_ERROR_NOMEMORY))
    } else if rc == pcre2_sys::PCRE2_ERROR_CALLOUT {
        if probe.budget_exceeded() {
            Err(Pcre2Error::limit(pcre2_sys::PCRE2_ERROR_MATCHLIMIT))
        } else {
            Err(Pcre2Error::cancelled())
        }
    } else if matches!(
        rc,
        pcre2_sys::PCRE2_ERROR_MATCHLIMIT
            | pcre2_sys::PCRE2_ERROR_DEPTHLIMIT
            | pcre2_sys::PCRE2_ERROR_HEAPLIMIT
            | pcre2_sys::PCRE2_ERROR_JIT_STACKLIMIT
    ) {
        Err(Pcre2Error::limit(rc))
    } else {
        Err(Pcre2Error::matching(rc))
    }
}

/// Fast-tier `pcre2_match_8` execution on `fast_code` (compiled without
/// `PCRE2_AUTO_CALLOUT`): zero `CalloutGuard` / `pcre2_set_callout_8` FFI.
fn exec_match_fast(
    code: &Code,
    ctx: &mut MatchContext,
    data: &mut MatchData,
    subject: &[u8],
    start: usize,
) -> Result<bool, Pcre2Error> {
    let start = normalize_start(code, subject, start);
    let len = subject.len();
    let subject_ptr = if subject.is_empty() {
        EMPTY_SENTINEL.as_ptr()
    } else {
        subject.as_ptr()
    };
    // SAFETY: `code` is immutable and valid, `subject_ptr` is valid for `len`
    // bytes with `start <= len`, `data` and `ctx` are uniquely borrowed, and
    // we pass options `0` (invalid UTF-8 is handled safely via
    // `PCRE2_MATCH_INVALID_UTF` set at compile time).
    let rc = unsafe {
        pcre2_sys::pcre2_match_8(
            code.as_ptr(),
            subject_ptr,
            len,
            start,
            0,
            data.as_mut_ptr(),
            ctx.as_mut_ptr(),
        )
    };
    classify_match_rc(rc, CancelProbe::default())
}

/// Callout-tier `pcre2_match_8` execution on `callout_code` (compiled with
/// `PCRE2_AUTO_CALLOUT`), enforcing full limits and the lock-free cancellation
/// and cumulative budget probe.
fn exec_match_callout(
    code: &Code,
    ctx: &mut MatchContext,
    data: &mut MatchData,
    subject: &[u8],
    start: usize,
    probe: CancelProbe<'_>,
) -> Result<bool, Pcre2Error> {
    let start = normalize_start(code, subject, start);
    let len = subject.len();
    let subject_ptr = if subject.is_empty() {
        EMPTY_SENTINEL.as_ptr()
    } else {
        subject.as_ptr()
    };

    let active = probe.is_active();
    let mut callout_state = CalloutState { ticks: 0, probe };
    // SAFETY: `callout_state` lives on this stack frame until after
    // `callout_guard` drops at the end of `exec_match_callout`, and PCRE2
    // executes synchronously on the current thread.
    let mut callout_guard =
        unsafe { CalloutGuard::install(ctx, ptr::from_mut(&mut callout_state), active)? };

    // SAFETY: `code` is immutable and valid, `subject_ptr` is valid for `len`
    // bytes with `start <= len`, `data` and `ctx` are uniquely borrowed, and
    // we pass options `0` (invalid UTF-8 is handled safely via
    // `PCRE2_MATCH_INVALID_UTF` set at compile time).
    let rc = unsafe {
        pcre2_sys::pcre2_match_8(
            code.as_ptr(),
            subject_ptr,
            len,
            start,
            0,
            data.as_mut_ptr(),
            callout_guard.ctx_ptr(),
        )
    };
    drop(callout_guard);
    classify_match_rc(rc, probe)
}

/// Advance past a zero-width match at `end` without splitting a `\r\n` pair
/// (under `crlf`) or landing inside a multi-byte UTF-8 sequence (under `utf`).
fn advance_after_empty_match(haystack: &[u8], end: usize, utf: bool, crlf: bool) -> usize {
    if crlf && haystack.get(end..end.saturating_add(2)) == Some(b"\r\n") {
        end.saturating_add(2)
    } else if utf {
        let mut next = end.saturating_add(1);
        while next < haystack.len() && (haystack[next] & 0xC0) == 0x80 {
            next += 1;
        }
        next
    } else {
        end.saturating_add(1)
    }
}

/// Reusable per-worker scratch: fast-tier match context (no callouts, bounded
/// `FAST_MATCH_LIMIT`), lazily-created callout-tier match context (full limits),
/// and shared match ovector data.
struct MatchScratch {
    fast_ctx: MatchContext,
    budgeted_fast_ctx: Option<MatchContext>,
    callout_ctx: Option<MatchContext>,
    data: MatchData,
}

impl MatchScratch {
    fn new(core: &Pcre2Core) -> Result<Self, Pcre2Error> {
        let fast_limits = core.fast_limits();
        let fast_ctx = MatchContext::new(fast_limits, core.fast_code.compiled_jit)?;
        let data = MatchData::from_code(&core.fast_code)?;
        Ok(Self {
            fast_ctx,
            budgeted_fast_ctx: None,
            callout_ctx: None,
            data,
        })
    }

    fn find_at(
        &mut self,
        core: &Pcre2Core,
        subject: &[u8],
        start: usize,
        probe: CancelProbe<'_>,
    ) -> Result<Option<(usize, usize)>, Pcre2Error> {
        let matched = core.exec_two_tier(
            &mut self.fast_ctx,
            &mut self.budgeted_fast_ctx,
            &mut self.callout_ctx,
            &mut self.data,
            subject,
            start,
            probe,
        )?;
        if !matched {
            return Ok(None);
        }
        let ovec = self.data.ovector();
        let (Some(&s), Some(&e)) = (ovec.first(), ovec.get(1)) else {
            return Err(Pcre2Error::matching(pcre2_sys::PCRE2_ERROR_NOMEMORY));
        };
        if s == pcre2_sys::PCRE2_UNSET || e == pcre2_sys::PCRE2_UNSET || s > e {
            return Ok(None);
        }
        Ok(Some((s, e)))
    }
}

thread_local! {
    static THREAD_SCRATCH: RefCell<Vec<(u64, MatchScratch)>> = const { RefCell::new(Vec::new()) };
}

/// RAII checkout of a `MatchScratch` from the current worker thread's
/// lock-free scratch cache. Never holds a `RefCell` borrow across matching or
/// user callbacks, so re-entrant calls safely allocate a fresh scratch.
struct ThreadScratchGuard {
    matcher_id: u64,
    scratch: Option<MatchScratch>,
}

impl ThreadScratchGuard {
    fn acquire(core: &Pcre2Core) -> Result<Self, Pcre2Error> {
        let existing = THREAD_SCRATCH.with(|cell| {
            let Ok(mut entries) = cell.try_borrow_mut() else {
                return None;
            };
            let pos = entries.iter().rposition(|(id, _)| *id == core.id)?;
            Some(entries.swap_remove(pos).1)
        });
        let scratch = match existing {
            Some(scratch) => scratch,
            None => MatchScratch::new(core)?,
        };
        Ok(Self {
            matcher_id: core.id,
            scratch: Some(scratch),
        })
    }

    fn get_mut(&mut self) -> Result<&mut MatchScratch, Pcre2Error> {
        self.scratch
            .as_mut()
            .ok_or_else(|| Pcre2Error::allocation("missing PCRE2 match scratch"))
    }
}

impl Drop for ThreadScratchGuard {
    fn drop(&mut self) {
        let Some(scratch) = self.scratch.take() else {
            return;
        };
        let _ = THREAD_SCRATCH.try_with(|cell| {
            if let Ok(mut entries) = cell.try_borrow_mut() {
                if entries.len() >= THREAD_SCRATCH_CAP {
                    entries.remove(0);
                }
                entries.push((self.matcher_id, scratch));
            }
        });
    }
}

/// Builder for [`Pcre2Matcher`], mirroring `grep_pcre2::RegexMatcherBuilder`'s
/// dialect flags while adding native execution limits and auto-callout support.
#[derive(Clone, Debug)]
pub(crate) struct Pcre2MatcherBuilder {
    caseless: bool,
    case_smart: bool,
    dotall: bool,
    multi_line: bool,
    crlf: bool,
    word: bool,
    utf: bool,
    ucp: bool,
    jit_if_available: bool,
    auto_callout: bool,
    limits: Pcre2Limits,
}

impl Default for Pcre2MatcherBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl Pcre2MatcherBuilder {
    pub(crate) fn new() -> Self {
        Self {
            caseless: false,
            case_smart: false,
            dotall: false,
            multi_line: false,
            crlf: false,
            word: false,
            utf: false,
            ucp: false,
            jit_if_available: false,
            auto_callout: true,
            limits: Pcre2Limits::default(),
        }
    }

    pub(crate) fn caseless(&mut self, yes: bool) -> &mut Self {
        self.caseless = yes;
        self
    }

    pub(crate) fn case_smart(&mut self, yes: bool) -> &mut Self {
        self.case_smart = yes;
        self
    }

    pub(crate) fn dotall(&mut self, yes: bool) -> &mut Self {
        self.dotall = yes;
        self
    }

    pub(crate) fn multi_line(&mut self, yes: bool) -> &mut Self {
        self.multi_line = yes;
        self
    }

    pub(crate) fn crlf(&mut self, yes: bool) -> &mut Self {
        self.crlf = yes;
        self
    }

    pub(crate) fn word(&mut self, yes: bool) -> &mut Self {
        self.word = yes;
        self
    }

    pub(crate) fn utf(&mut self, yes: bool) -> &mut Self {
        self.utf = yes;
        self
    }

    pub(crate) fn ucp(&mut self, yes: bool) -> &mut Self {
        self.ucp = yes;
        self
    }

    pub(crate) fn jit_if_available(&mut self, yes: bool) -> &mut Self {
        self.jit_if_available = yes;
        self
    }

    pub(crate) fn auto_callout(&mut self, yes: bool) -> &mut Self {
        self.auto_callout = yes;
        self
    }

    #[cfg(test)]
    pub(crate) fn limits(&mut self, limits: Pcre2Limits) -> &mut Self {
        self.limits = limits;
        self
    }

    pub(crate) fn build(&self, pattern: &str) -> Result<Pcre2Matcher, Pcre2Error> {
        let mut singlepat = format!("(?:{pattern})");
        let mut caseless = self.caseless;
        if self.case_smart && !has_uppercase_literal(&singlepat) {
            caseless = true;
        }
        if self.word {
            singlepat = format!(r"(?<!\w)(?:{singlepat})(?!\w)");
        }

        let mut options: u32 = 0;
        if caseless {
            options |= pcre2_sys::PCRE2_CASELESS;
        }
        if self.dotall {
            options |= pcre2_sys::PCRE2_DOTALL;
        }
        if self.multi_line {
            options |= pcre2_sys::PCRE2_MULTILINE;
        }
        if self.ucp {
            options |=
                pcre2_sys::PCRE2_UCP | pcre2_sys::PCRE2_UTF | pcre2_sys::PCRE2_MATCH_INVALID_UTF;
        } else if self.utf {
            options |= pcre2_sys::PCRE2_UTF | pcre2_sys::PCRE2_MATCH_INVALID_UTF;
        }

        let fast_code = compile_code(&singlepat, options, self.crlf, self.jit_if_available)?;
        let capture_count = fast_code.capture_count()?;
        let names = fast_code.capture_name_map()?;
        Ok(Pcre2Matcher {
            core: Arc::new(Pcre2Core {
                id: NEXT_MATCHER_ID.fetch_add(1, Ordering::Relaxed),
                pattern: Arc::from(pattern),
                singlepat,
                base_options: options,
                crlf: self.crlf,
                jit_if_available: self.jit_if_available,
                auto_callout: self.auto_callout,
                fast_code,
                callout_code: OnceLock::new(),
                use_callout: AtomicBool::new(false),
                fast_budgeted_calls: AtomicU64::new(0),
                limits: self.limits,
                capture_count,
                names,
            }),
        })
    }
}

fn compile_code(
    singlepat: &str,
    options: u32,
    crlf: bool,
    jit_if_available: bool,
) -> Result<Code, Pcre2Error> {
    let mut compile_ctx = CompileContext::new()?;
    if crlf {
        compile_ctx.set_newline(pcre2_sys::PCRE2_NEWLINE_ANYCRLF)?;
    }
    let mut code = Code::compile(singlepat, options, crlf, compile_ctx)?;
    if jit_if_available {
        code.try_jit_compile();
    }
    Ok(code)
}

/// Same smart-case heuristic as `grep-pcre2`: ignore escaped characters and
/// disable case-insensitivity if any unescaped literal is uppercase.
fn has_uppercase_literal(pattern: &str) -> bool {
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c.is_uppercase() {
            return true;
        }
    }
    false
}

/// Shared immutable state and lazy callout-tier promotion behind [`Pcre2Matcher`].
struct Pcre2Core {
    id: u64,
    pattern: Arc<str>,
    singlepat: String,
    base_options: u32,
    crlf: bool,
    jit_if_available: bool,
    auto_callout: bool,
    /// Fast-tier compiled pattern WITHOUT `PCRE2_AUTO_CALLOUT` so PCRE2's JIT
    /// keeps full SIMD fast-prefix and literal optimizations enabled.
    fast_code: Code,
    /// Lazily-compiled callout-tier pattern WITH `PCRE2_AUTO_CALLOUT`, built
    /// only if a match trips [`FAST_MATCH_LIMIT`] or >50% of a cumulative
    /// [`CalloutBudget`] is consumed.
    callout_code: OnceLock<Result<Code, Pcre2Error>>,
    /// Once any worker observes backtracking past [`FAST_MATCH_LIMIT`], all
    /// workers sharing this matcher route directly to `callout_code`.
    use_callout: AtomicBool,
    /// Number of fast-tier matches run while a [`CalloutBudget`] was attached;
    /// once [`BUDGETED_FAST_CALL_CAP`] is reached, budgeted scans route to
    /// `callout_code` so multi-match backtracking stays strictly bounded.
    fast_budgeted_calls: AtomicU64,
    limits: Pcre2Limits,
    capture_count: usize,
    names: HashMap<String, usize>,
}

impl Pcre2Core {
    fn fast_limits(&self) -> Pcre2Limits {
        Pcre2Limits {
            match_limit: if self.auto_callout {
                self.limits.match_limit.min(FAST_MATCH_LIMIT)
            } else {
                self.limits.match_limit
            },
            ..self.limits
        }
    }

    fn budgeted_fast_limits(&self) -> Pcre2Limits {
        Pcre2Limits {
            match_limit: if self.auto_callout {
                self.limits.match_limit.min(BUDGETED_FAST_MATCH_LIMIT)
            } else {
                self.limits.match_limit
            },
            ..self.limits
        }
    }

    fn callout_code(&self) -> Result<&Code, Pcre2Error> {
        let compiled = self.callout_code.get_or_init(|| {
            compile_code(
                &self.singlepat,
                self.base_options | pcre2_sys::PCRE2_AUTO_CALLOUT,
                self.crlf,
                self.jit_if_available,
            )
        });
        compiled.as_ref().map_err(Clone::clone)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "internal fast/callout context dispatch sharing MatchScratch fields without extra wrapper allocations"
    )]
    fn exec_two_tier(
        &self,
        fast_ctx: &mut MatchContext,
        budgeted_fast_ctx: &mut Option<MatchContext>,
        callout_ctx: &mut Option<MatchContext>,
        data: &mut MatchData,
        subject: &[u8],
        start: usize,
        probe: CancelProbe<'_>,
    ) -> Result<bool, Pcre2Error> {
        if start > subject.len() {
            return Err(Pcre2Error::matching(pcre2_sys::PCRE2_ERROR_BADOFFSET));
        }
        if probe.is_active() && probe.poll_aborted() {
            return if probe.budget_exceeded() {
                Err(Pcre2Error::limit(pcre2_sys::PCRE2_ERROR_MATCHLIMIT))
            } else {
                Err(Pcre2Error::cancelled())
            };
        }
        let has_budget = probe.callout_budget.is_some();
        let large_subject_active = probe.is_active() && subject.len() > FAST_TIER_MAX_SUBJECT_BYTES;
        let budget_exhausted_fast = has_budget
            && (probe.should_bypass_fast_for_budget()
                || self.fast_budgeted_calls.load(Ordering::Relaxed) >= BUDGETED_FAST_CALL_CAP);
        let run_callout = self.auto_callout
            && (self.use_callout.load(Ordering::Acquire)
                || large_subject_active
                || budget_exhausted_fast);
        if !run_callout {
            if has_budget && self.auto_callout {
                let can_promote = BUDGETED_FAST_MATCH_LIMIT < self.limits.match_limit;
                if budgeted_fast_ctx.is_none() {
                    *budgeted_fast_ctx = Some(MatchContext::new(
                        self.budgeted_fast_limits(),
                        self.fast_code.compiled_jit,
                    )?);
                }
                let ctx = budgeted_fast_ctx
                    .as_mut()
                    .ok_or_else(|| Pcre2Error::allocation("missing PCRE2 budgeted fast context"))?;
                self.fast_budgeted_calls.fetch_add(1, Ordering::Relaxed);
                match exec_match_fast(&self.fast_code, ctx, data, subject, start) {
                    Ok(matched) => {
                        if probe.charge_budget(1) {
                            return Err(Pcre2Error::limit(pcre2_sys::PCRE2_ERROR_MATCHLIMIT));
                        }
                        return Ok(matched);
                    }
                    Err(err) if can_promote && err.code == pcre2_sys::PCRE2_ERROR_MATCHLIMIT => {
                        self.use_callout.store(true, Ordering::Release);
                        data.reset_ovector();
                    }
                    Err(err) => return Err(err),
                }
            } else {
                let can_promote = self.auto_callout && FAST_MATCH_LIMIT < self.limits.match_limit;
                match exec_match_fast(&self.fast_code, fast_ctx, data, subject, start) {
                    Ok(matched) => {
                        if probe.charge_budget(1) {
                            return Err(Pcre2Error::limit(pcre2_sys::PCRE2_ERROR_MATCHLIMIT));
                        }
                        return Ok(matched);
                    }
                    Err(err) if can_promote && err.code == pcre2_sys::PCRE2_ERROR_MATCHLIMIT => {
                        self.use_callout.store(true, Ordering::Release);
                        data.reset_ovector();
                    }
                    Err(err) => return Err(err),
                }
            }
        }
        if probe.is_active() && probe.poll_aborted() {
            return if probe.budget_exceeded() {
                Err(Pcre2Error::limit(pcre2_sys::PCRE2_ERROR_MATCHLIMIT))
            } else {
                Err(Pcre2Error::cancelled())
            };
        }
        let code = self.callout_code()?;
        if callout_ctx.is_none() {
            *callout_ctx = Some(MatchContext::new(self.limits, code.compiled_jit)?);
        }
        let ctx = callout_ctx
            .as_mut()
            .ok_or_else(|| Pcre2Error::allocation("missing PCRE2 callout context"))?;
        exec_match_callout(code, ctx, data, subject, start, probe)
    }
}

/// Compiled native PCRE2 matcher implementing [`grep_matcher::Matcher`].
///
/// Cloning shares the immutable compiled `fast_code` and lazy `callout_code`
/// behind an `Arc`; each worker thread reuses its own lock-free thread-local
/// `MatchScratch` (`MatchContext` / `MatchData` / JIT stack) with zero mutex
/// contention.
#[derive(Clone)]
pub(crate) struct Pcre2Matcher {
    core: Arc<Pcre2Core>,
}

impl fmt::Debug for Pcre2Matcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pcre2Matcher")
            .field("pattern", &self.core.pattern)
            .field("jit", &self.core.fast_code.compiled_jit)
            .field("limits", &self.core.limits)
            .finish()
    }
}

impl Pcre2Matcher {
    fn acquire_scratch(&self) -> Result<ThreadScratchGuard, Pcre2Error> {
        ThreadScratchGuard::acquire(&self.core)
    }

    /// Borrow this matcher with a lock-free cancellation probe attached for
    /// `grep_matcher::Matcher` consumers (such as `text_search`).
    pub(crate) fn with_cancel<'a>(&self, probe: CancelProbe<'a>) -> CancellablePcre2Matcher<'a> {
        CancellablePcre2Matcher {
            inner: self.clone(),
            probe,
        }
    }

    pub(crate) fn find_at_with_cancel(
        &self,
        haystack: &[u8],
        at: usize,
        probe: CancelProbe<'_>,
    ) -> Result<Option<Match>, Pcre2Error> {
        let mut guard = self.acquire_scratch()?;
        let found = guard.get_mut()?.find_at(&self.core, haystack, at, probe)?;
        Ok(found.map(|(s, e)| Match::new(s, e)))
    }

    pub(crate) fn try_find_iter_at_with_cancel<F, E>(
        &self,
        haystack: &[u8],
        at: usize,
        probe: CancelProbe<'_>,
        mut matched: F,
    ) -> Result<Result<(), E>, Pcre2Error>
    where
        F: FnMut(Match) -> Result<bool, E>,
    {
        let mut guard = self.acquire_scratch()?;
        let scratch = guard.get_mut()?;
        let mut last_end = at;
        let mut last_match: Option<usize> = None;
        let utf = self.core.fast_code.utf;
        let crlf = self.core.fast_code.crlf;
        while last_end <= haystack.len() {
            let Some((start, end)) = scratch.find_at(&self.core, haystack, last_end, probe)? else {
                break;
            };
            if start == end {
                last_end = advance_after_empty_match(haystack, end, utf, crlf);
                if Some(end) == last_match {
                    continue;
                }
            } else {
                last_end = end;
            }
            last_match = Some(end);
            match matched(Match::new(start, end)) {
                Ok(true) => continue,
                Ok(false) => return Ok(Ok(())),
                Err(err) => return Ok(Err(err)),
            }
        }
        Ok(Ok(()))
    }

    fn captures_at_with_cancel(
        &self,
        haystack: &[u8],
        at: usize,
        caps: &mut Pcre2Captures,
        probe: CancelProbe<'_>,
    ) -> Result<bool, Pcre2Error> {
        // Clear any offsets from a prior match so unset trailing groups and
        // non-matching calls always observe `PCRE2_UNSET`.
        caps.data.reset_ovector();
        let mut guard = self.acquire_scratch()?;
        let scratch = guard.get_mut()?;
        self.core.exec_two_tier(
            &mut scratch.fast_ctx,
            &mut scratch.budgeted_fast_ctx,
            &mut scratch.callout_ctx,
            &mut caps.data,
            haystack,
            at,
            probe,
        )
    }

    #[cfg(test)]
    pub(crate) fn is_jit_compiled(&self) -> bool {
        self.core.fast_code.compiled_jit
    }

    #[cfg(test)]
    pub(crate) fn is_promoted_to_callout(&self) -> bool {
        self.core.use_callout.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn has_compiled_callout(&self) -> bool {
        self.core.callout_code.get().is_some()
    }
}

/// Capture offsets for one [`Pcre2Matcher`] match.
pub(crate) struct Pcre2Captures {
    data: MatchData,
}

impl fmt::Debug for Pcre2Captures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pcre2Captures")
            .field("len", &self.len())
            .finish()
    }
}

impl Captures for Pcre2Captures {
    fn len(&self) -> usize {
        self.data.pair_count()
    }

    fn get(&self, i: usize) -> Option<Match> {
        let start_idx = i.checked_mul(2)?;
        let end_idx = start_idx.checked_add(1)?;
        let ovec = self.data.ovector();
        let start = *ovec.get(start_idx)?;
        let end = *ovec.get(end_idx)?;
        if start == pcre2_sys::PCRE2_UNSET || end == pcre2_sys::PCRE2_UNSET || start > end {
            return None;
        }
        Some(Match::new(start, end))
    }
}

impl Matcher for Pcre2Matcher {
    type Captures = Pcre2Captures;
    type Error = Pcre2Error;

    fn find_at(&self, haystack: &[u8], at: usize) -> Result<Option<Match>, Self::Error> {
        self.find_at_with_cancel(haystack, at, CancelProbe::default())
    }

    fn new_captures(&self) -> Result<Self::Captures, Self::Error> {
        Ok(Pcre2Captures {
            data: MatchData::from_code(&self.core.fast_code)?,
        })
    }

    fn capture_count(&self) -> usize {
        self.core.capture_count
    }

    fn capture_index(&self, name: &str) -> Option<usize> {
        self.core.names.get(name).copied()
    }

    fn try_find_iter<F, E>(&self, haystack: &[u8], matched: F) -> Result<Result<(), E>, Self::Error>
    where
        F: FnMut(Match) -> Result<bool, E>,
    {
        self.try_find_iter_at_with_cancel(haystack, 0, CancelProbe::default(), matched)
    }

    fn try_find_iter_at<F, E>(
        &self,
        haystack: &[u8],
        at: usize,
        matched: F,
    ) -> Result<Result<(), E>, Self::Error>
    where
        F: FnMut(Match) -> Result<bool, E>,
    {
        self.try_find_iter_at_with_cancel(haystack, at, CancelProbe::default(), matched)
    }

    fn captures_at(
        &self,
        haystack: &[u8],
        at: usize,
        caps: &mut Self::Captures,
    ) -> Result<bool, Self::Error> {
        self.captures_at_with_cancel(haystack, at, caps, CancelProbe::default())
    }
}

/// [`Pcre2Matcher`] paired with a borrowed lock-free [`CancelProbe`] for
/// scoped multi-threaded searches.
#[derive(Clone)]
pub(crate) struct CancellablePcre2Matcher<'a> {
    inner: Pcre2Matcher,
    probe: CancelProbe<'a>,
}

impl Matcher for CancellablePcre2Matcher<'_> {
    type Captures = Pcre2Captures;
    type Error = Pcre2Error;

    fn find_at(&self, haystack: &[u8], at: usize) -> Result<Option<Match>, Self::Error> {
        self.inner.find_at_with_cancel(haystack, at, self.probe)
    }

    fn new_captures(&self) -> Result<Self::Captures, Self::Error> {
        self.inner.new_captures()
    }

    fn capture_count(&self) -> usize {
        self.inner.capture_count()
    }

    fn capture_index(&self, name: &str) -> Option<usize> {
        self.inner.capture_index(name)
    }

    fn try_find_iter<F, E>(&self, haystack: &[u8], matched: F) -> Result<Result<(), E>, Self::Error>
    where
        F: FnMut(Match) -> Result<bool, E>,
    {
        self.inner
            .try_find_iter_at_with_cancel(haystack, 0, self.probe, matched)
    }

    fn try_find_iter_at<F, E>(
        &self,
        haystack: &[u8],
        at: usize,
        matched: F,
    ) -> Result<Result<(), E>, Self::Error>
    where
        F: FnMut(Match) -> Result<bool, E>,
    {
        self.inner
            .try_find_iter_at_with_cancel(haystack, at, self.probe, matched)
    }

    fn captures_at(
        &self,
        haystack: &[u8],
        at: usize,
        caps: &mut Self::Captures,
    ) -> Result<bool, Self::Error> {
        self.inner
            .captures_at_with_cancel(haystack, at, caps, self.probe)
    }
}

#[cfg(test)]
mod tests;
