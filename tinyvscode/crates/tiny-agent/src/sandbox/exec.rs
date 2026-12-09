//! Non-`PTY` `ExecGovernor` for coding agents (`ACP` `terminal/*`): `Stdio::null()` stdin,
//! non-interactive `CI` environment, `1 MiB` bounded output ring, idle-output stall kill,
//! background `nice` priority, and counting semaphore for heavy build commands.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};

use crate::exec_runner::{kill_session, lossy_utf8_boundary, run_session};

/// Hard ceiling on buffered `stdout` + `stderr` per `ExecGovernor` session (`1 MiB`).
pub const MAX_EXEC_OUTPUT_BYTES: usize = 1 << 20;
/// Maximum simultaneous retained terminal handles per `ExecGovernor`.
pub const MAX_ACTIVE_TERMINALS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitOutcome {
    pub exit_code: Option<i32>,
    pub signal: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalOutput {
    pub output: String,
    pub truncated: bool,
    pub exit_status: Option<ExitOutcome>,
}

#[derive(Debug, Clone)]
pub struct ExecSpec {
    pub command: String,
    pub args: Option<Vec<String>>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub output_byte_limit: Option<usize>,
    pub wall_timeout: Option<Duration>,
}

/// Counting semaphore limiting concurrent heavy build commands across one or more [`ExecGovernor`]s.
#[derive(Debug)]
pub struct BuildSemaphore {
    max_slots: usize,
    in_use: Mutex<usize>,
    pub(crate) cvar: Condvar,
}

impl BuildSemaphore {
    /// Creates a shared semaphore clamped to `1..=8` concurrent build slots.
    pub fn new(max_slots: usize) -> Arc<Self> {
        Arc::new(Self {
            max_slots: max_slots.clamp(1, 8),
            in_use: Mutex::new(0),
            cvar: Condvar::new(),
        })
    }

    /// Number of heavy build slots currently held.
    pub fn in_use_count(&self) -> usize {
        *self.in_use.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Maximum simultaneous heavy build slots allowed by this semaphore.
    pub fn max_slots(&self) -> usize {
        self.max_slots
    }

    pub(crate) fn acquire(self: &Arc<Self>, stop: &AtomicBool) -> Option<SlotPermit> {
        let mut guard = self.in_use.lock().unwrap_or_else(PoisonError::into_inner);
        while *guard >= self.max_slots {
            if stop.load(Ordering::Acquire) {
                return None;
            }
            let (next, _) = self
                .cvar
                .wait_timeout(guard, Duration::from_millis(50))
                .unwrap_or_else(PoisonError::into_inner);
            guard = next;
        }
        *guard += 1;
        Some(SlotPermit(Arc::clone(self)))
    }
}

pub(crate) struct SlotPermit(Arc<BuildSemaphore>);

impl Drop for SlotPermit {
    fn drop(&mut self) {
        let mut guard = self.0.in_use.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = guard.saturating_sub(1);
        drop(guard);
        self.0.cvar.notify_one();
    }
}

pub(crate) struct SessionBuf {
    pub bytes: Vec<u8>,
    pub cap: usize,
    pub truncated: bool,
    pub exit: Option<ExitOutcome>,
}

pub(crate) struct ManagedSession {
    pub pid: AtomicU64,
    pub cancelled: AtomicBool,
    pub last_io_ms: AtomicU64,
    pub started: Instant,
    pub state: Mutex<SessionBuf>,
    pub done_cvar: Condvar,
}

impl ManagedSession {
    pub(crate) fn push_bytes(&self, chunk: &[u8]) {
        let elapsed_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.last_io_ms.store(elapsed_ms, Ordering::Release);
        let mut buf = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let cap = buf.cap;
        if chunk.len() >= cap {
            buf.bytes.clear();
            buf.bytes.extend_from_slice(&chunk[chunk.len() - cap..]);
            buf.truncated = true;
            return;
        }
        let overflow = buf
            .bytes
            .len()
            .saturating_add(chunk.len())
            .saturating_sub(cap);
        if overflow > 0 {
            buf.bytes.drain(0..overflow);
            buf.truncated = true;
        }
        buf.bytes.extend_from_slice(chunk);
    }

    pub(crate) fn finish(&self, outcome: ExitOutcome) {
        let mut buf = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if buf.exit.is_none() {
            buf.exit = Some(outcome);
        }
        drop(buf);
        self.done_cvar.notify_all();
    }
}

/// Governor managing non-`PTY` subprocesses for one `ACP` session.
#[derive(Clone)]
pub struct ExecGovernor {
    inner: Arc<GovernorInner>,
}

pub(crate) struct GovernorInner {
    next_id: AtomicU64,
    pub(crate) stopped: AtomicBool,
    pub(crate) idle_timeout: Duration,
    pub(crate) build_sem: Arc<BuildSemaphore>,
    /// Variables every command gets before its own `env` (a sandbox's isolation variables).
    base_env: Vec<(String, String)>,
    sessions: Mutex<HashMap<String, Arc<ManagedSession>>>,
}

impl ExecGovernor {
    /// Creates a governor backed by its own private [`BuildSemaphore`].
    pub fn new(max_concurrent_builds: usize, idle_timeout: Duration) -> Self {
        Self::with_semaphore(BuildSemaphore::new(max_concurrent_builds), idle_timeout)
    }

    /// Creates a governor sharing `semaphore` with other windows or `ACP` sessions.
    pub fn with_semaphore(semaphore: Arc<BuildSemaphore>, idle_timeout: Duration) -> Self {
        Self::with_env(semaphore, idle_timeout, Vec::new())
    }

    /// Like [`Self::with_semaphore`], and every command gets `base_env` before its own `env`,
    /// which may override it (a sandbox's `PORT_BASE`, `TMPDIR` and `CARGO_TARGET_DIR`).
    pub fn with_env(
        semaphore: Arc<BuildSemaphore>,
        idle_timeout: Duration,
        base_env: Vec<(String, String)>,
    ) -> Self {
        Self {
            inner: Arc::new(GovernorInner {
                next_id: AtomicU64::new(1),
                stopped: AtomicBool::new(false),
                idle_timeout: idle_timeout.max(Duration::from_millis(50)),
                build_sem: semaphore,
                base_env,
                sessions: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// Shared [`BuildSemaphore`] used to throttle heavy build commands.
    pub fn semaphore(&self) -> Arc<BuildSemaphore> {
        Arc::clone(&self.inner.build_sem)
    }

    /// Spawns a non-interactive command in its own process group and returns its `terminalId`.
    pub fn create(&self, spec: ExecSpec) -> Result<String> {
        self.create_inner(spec, false)
    }

    /// Spawns a background (`action: "start"`) command with OS background `QoS` without holding
    /// a foreground [`BuildSemaphore`] slot across the session lifetime.
    pub fn create_background(&self, spec: ExecSpec) -> Result<String> {
        self.create_inner(spec, true)
    }

    fn create_inner(&self, spec: ExecSpec, background: bool) -> Result<String> {
        if self.inner.stopped.load(Ordering::Acquire) {
            bail!("exec governor is stopped");
        }
        if spec.command.trim().is_empty() {
            bail!("`command` must not be empty");
        }
        let mut map = self
            .inner
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if map.len() >= MAX_ACTIVE_TERMINALS {
            bail!(
                "too many active agent terminals (max {MAX_ACTIVE_TERMINALS}); call `terminal/release` first"
            );
        }
        let id = format!(
            "term-{}",
            self.inner.next_id.fetch_add(1, Ordering::Relaxed)
        );
        let cap = spec
            .output_byte_limit
            .unwrap_or(MAX_EXEC_OUTPUT_BYTES)
            .clamp(256, MAX_EXEC_OUTPUT_BYTES);
        let session = Arc::new(ManagedSession {
            pid: AtomicU64::new(0),
            cancelled: AtomicBool::new(false),
            last_io_ms: AtomicU64::new(0),
            started: Instant::now(),
            state: Mutex::new(SessionBuf {
                bytes: Vec::new(),
                cap,
                truncated: false,
                exit: None,
            }),
            done_cvar: Condvar::new(),
        });
        map.insert(id.clone(), Arc::clone(&session));
        drop(map);

        let spec = ExecSpec {
            env: self
                .inner
                .base_env
                .iter()
                .cloned()
                .chain(spec.env)
                .collect(),
            ..spec
        };
        let inner = Arc::clone(&self.inner);
        let id_cleanup = id.clone();
        if let Err(err) = std::thread::Builder::new()
            .name(format!("agent-exec-{id}"))
            .spawn(move || {
                // Waiters can start more work as soon as we publish completion.
                // Returning from the runner releases its build permit first.
                let exit = run_session(&inner, &session, &spec, background);
                session.finish(exit);
            })
        {
            self.inner
                .sessions
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&id_cleanup);
            return Err(err).context("could not start agent exec thread");
        }
        Ok(id)
    }

    pub fn output(&self, terminal_id: &str) -> Result<TerminalOutput> {
        let session = self.get_session(terminal_id)?;
        let buf = session.state.lock().unwrap_or_else(PoisonError::into_inner);
        let text = lossy_utf8_boundary(&buf.bytes, buf.truncated);
        Ok(TerminalOutput {
            output: text,
            truncated: buf.truncated,
            exit_status: buf.exit.clone(),
        })
    }

    pub fn wait_for_exit(&self, terminal_id: &str, timeout: Duration) -> Result<ExitOutcome> {
        let session = self.get_session(terminal_id)?;
        let deadline = Instant::now() + timeout;
        let mut buf = session.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(exit) = &buf.exit {
                return Ok(exit.clone());
            }
            let now = Instant::now();
            if now >= deadline {
                bail!("timed out waiting for `{terminal_id}` to exit");
            }
            let (next, _) = session
                .done_cvar
                .wait_timeout(buf, deadline - now)
                .unwrap_or_else(PoisonError::into_inner);
            buf = next;
        }
    }

    pub fn kill(&self, terminal_id: &str) -> Result<()> {
        let session = self.get_session(terminal_id)?;
        kill_session(&session);
        Ok(())
    }

    pub fn release(&self, terminal_id: &str) -> Result<()> {
        let removed = self
            .inner
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(terminal_id);
        let Some(session) = removed else {
            bail!("unknown `terminalId` `{terminal_id}`");
        };
        kill_session(&session);
        Ok(())
    }

    pub fn kill_all(&self) {
        self.inner.stopped.store(true, Ordering::Release);
        let drained: Vec<Arc<ManagedSession>> = self
            .inner
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain()
            .map(|(_, s)| s)
            .collect();
        self.inner.build_sem.cvar.notify_all();
        for session in drained {
            kill_session(&session);
        }
    }

    fn get_session(&self, terminal_id: &str) -> Result<Arc<ManagedSession>> {
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(terminal_id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("unknown `terminalId` `{terminal_id}`"))
    }
}

impl Drop for GovernorInner {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Ok(mut map) = self.sessions.lock() {
            for (_, session) in map.drain() {
                kill_session(&session);
            }
        }
    }
}
