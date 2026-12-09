//! One daemon session: its replay ring, ordered outbound subscriber queue, and platform-neutral
//! lifecycle management. Platform PTY I/O lives in [`super::session_pty`].

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use alacritty_terminal::tty;
use anyhow::Result;
use tiny_config::ipc::LocalStream;

use super::server::DaemonState;
use super::session_pty::{PtyHandle, prepare_pty, spawn_pty_reader};
use super::subscriber::{Subscriber, encode_wire_frame};
use super::wire::{
    TAG_DETACH, TAG_EXITED, TAG_RAW_INPUT, TAG_RAW_OUTPUT, TAG_READY, TAG_RESIZE, encode_ready,
    read_frame,
};

/// Maximum raw PTY output bytes buffered per daemon session for instant reattach (`512 KiB`).
const MAX_REPLAY_BYTES: usize = 512 << 10;
/// Grace period after `SIGHUP` before escalating to `SIGKILL` on an un-reaped shell group.
const KILL_ESCALATE_GRACE: Duration = Duration::from_millis(200);
/// Sentinel stored in [`SessionShared::exited_state`] while the shell is still running.
pub(super) const EXITED_NONE: i64 = i64::MIN;

pub(super) struct SessionOutput {
    pub(super) replay: VecDeque<u8>,
    pub(super) fg_proc: Option<String>,
    pub(super) exited: Option<i32>,
    pub(super) subscriber: Option<Arc<Subscriber>>,
}

pub(super) struct SessionShared {
    pub(super) shell_pid: u32,
    pub(super) pty: PtyHandle,
    pub(super) output: Mutex<SessionOutput>,
    pub(super) attached_gen: Arc<AtomicU64>,
    pub(super) exited_state: AtomicI64,
    pub(super) killed: AtomicBool,
    /// `true` once `finish_session` has reaped `pty`, forbidding any further signals to `shell_pid`.
    pub(super) reap_guard: Mutex<bool>,
    pub(super) reap_cv: Condvar,
}

impl SessionShared {
    /// Detaches and aborts `generation` if it is still the active subscriber, leaving any newer
    /// window attachment untouched.
    pub(super) fn detach_generation(&self, generation: u64) {
        let taken = {
            let mut out = lock(&self.output);
            if out
                .subscriber
                .as_ref()
                .is_some_and(|s| s.generation == generation)
            {
                let _ = self.attached_gen.compare_exchange(
                    generation,
                    0,
                    Ordering::AcqRel,
                    Ordering::Relaxed,
                );
                out.subscriber.take()
            } else {
                None
            }
        };
        if let Some(sub) = taken {
            sub.abort();
        }
    }

    /// Aborts whichever subscriber is currently attached (used on `TAG_KILL`).
    pub(super) fn abort_subscriber(&self) {
        let taken = {
            let mut out = lock(&self.output);
            self.attached_gen.store(0, Ordering::Release);
            out.subscriber.take()
        };
        if let Some(sub) = taken {
            sub.abort();
        }
    }

    /// Writes user keystrokes / terminal replies into the backing PTY.
    pub(super) fn write_pty_input(&self, bytes: &[u8]) {
        self.pty.write_input(bytes);
    }

    /// Applies a new terminal grid & cell pixel size to the backing PTY.
    pub(super) fn resize_pty(&self, cols: u16, lines: u16, cell_w: u16, cell_h: u16) {
        self.pty.resize(cols, lines, cell_w, cell_h);
    }

    /// Terminates this session's subscriber and signals the underlying shell process tree
    /// only while `pty` has not yet reaped `shell_pid`, escalating to `SIGKILL` after grace.
    pub(super) fn kill_session(self: &Arc<Self>, state: &Arc<DaemonState>) {
        self.killed.store(true, Ordering::SeqCst);
        self.abort_subscriber();
        {
            let reaped = lock(&self.reap_guard);
            if *reaped {
                return;
            }
            if self.pty.signal_hangup(self.shell_pid) {
                state.record_kill_signal();
            }
        }
        #[cfg(unix)]
        {
            let sess = Arc::clone(self);
            let st = Arc::clone(state);
            let _ = std::thread::Builder::new()
                .name("pty-kill-escalate".into())
                .spawn(move || {
                    let mut reaped = lock(&sess.reap_guard);
                    let deadline = Instant::now() + KILL_ESCALATE_GRACE;
                    while !*reaped {
                        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                            if PtyHandle::signal_force_kill(sess.shell_pid) {
                                st.record_kill_signal();
                            }
                            return;
                        };
                        reaped = sess
                            .reap_cv
                            .wait_timeout(reaped, rem)
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .0;
                    }
                });
        }
    }
}

/// Locks a daemon mutex. No daemon thread panics while it holds one, so none is poisoned.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Registers a freshly spawned PTY session, enqueues `TAG_READY` as frame #0, and starts its
/// background PTY reader thread.
#[cold]
pub(super) fn start_session(
    id: u64,
    pty: tty::Pty,
    out_stream: LocalStream,
    generation: u64,
    state: &Arc<DaemonState>,
) -> Result<Arc<SessionShared>> {
    let (shell_pid, pty_handle, reader_state) = prepare_pty(&pty)?;
    let attached_gen = Arc::new(AtomicU64::new(generation));
    let sub = Subscriber::create(id, generation, out_stream, Arc::clone(&attached_gen))?;
    let ready_frame = encode_wire_frame(TAG_READY, &encode_ready(id, shell_pid, None, None, &[]));
    let _ = sub.enqueue_raw_frame(ready_frame);

    let session = Arc::new(SessionShared {
        shell_pid,
        pty: pty_handle,
        output: Mutex::new(SessionOutput {
            replay: VecDeque::new(),
            fg_proc: None,
            exited: None,
            subscriber: Some(sub),
        }),
        attached_gen,
        exited_state: AtomicI64::new(EXITED_NONE),
        killed: AtomicBool::new(false),
        reap_guard: Mutex::new(false),
        reap_cv: Condvar::new(),
    });

    lock(&state.sessions).insert(id, Arc::clone(&session));
    spawn_pty_reader(
        id,
        pty,
        reader_state,
        Arc::clone(&session),
        Arc::clone(state),
    );
    Ok(session)
}

/// Forwards a window's input and resizes to the session until it detaches or disconnects, then
/// releases this attachment generation atomically.
#[cold]
pub(super) fn pump_client_inputs(
    stream: &mut LocalStream,
    session: &SessionShared,
    generation: u64,
) {
    while let Ok((tag, payload)) = read_frame(stream) {
        if session.killed.load(Ordering::Relaxed)
            || session.attached_gen.load(Ordering::Acquire) != generation
        {
            break;
        }
        match tag {
            TAG_RAW_INPUT => session.write_pty_input(&payload),
            TAG_RESIZE if payload.len() == 8 => {
                let cols = u16::from_be_bytes([payload[0], payload[1]]);
                let lines = u16::from_be_bytes([payload[2], payload[3]]);
                let cw = u16::from_be_bytes([payload[4], payload[5]]);
                let ch = u16::from_be_bytes([payload[6], payload[7]]);
                session.resize_pty(cols, lines, cw, ch);
            }
            TAG_DETACH => break,
            _ => {}
        }
    }
    session.detach_generation(generation);
}

/// Keeps the last [`MAX_REPLAY_BYTES`] of output inside `ring`.
fn remember_output(ring: &mut VecDeque<u8>, chunk: &[u8]) {
    if chunk.len() >= MAX_REPLAY_BYTES {
        ring.clear();
        ring.extend(chunk[chunk.len() - MAX_REPLAY_BYTES..].iter().copied());
    } else {
        let overflow = (ring.len() + chunk.len()).saturating_sub(MAX_REPLAY_BYTES);
        if overflow > 0 {
            ring.drain(..overflow);
        }
        ring.extend(chunk.iter().copied());
    }
}

/// Records `chunk` into the replay ring, enqueues it on the active subscriber, and paces if full.
pub(super) fn deliver_pty_chunk(session: &SessionShared, chunk: &[u8]) {
    let pace_sub = {
        let mut out = lock(&session.output);
        remember_output(&mut out.replay, chunk);
        let mut over_cap = false;
        if let Some(sub) = &out.subscriber {
            let (accepted, over) = sub.enqueue(TAG_RAW_OUTPUT, chunk);
            over_cap |= over;
            if !accepted {
                out.subscriber = None;
            }
        }
        over_cap.then(|| out.subscriber.clone()).flatten()
    };
    if let Some(sub) = pace_sub {
        sub.wait_for_capacity();
    }
}

/// Reaps the shell under `reap_guard` so no concurrent `kill_session` can signal a recycled PID,
/// records its exit code, and enqueues `TAG_EXITED` after all pending output.
pub(super) fn finish_session(
    id: u64,
    mut pty: tty::Pty,
    known_exit: Option<i32>,
    session: &SessionShared,
    state: &DaemonState,
) {
    let mut code = known_exit;
    if code.is_none() {
        let polls = if session.killed.load(Ordering::SeqCst) {
            100
        } else {
            10
        };
        for _ in 0..polls {
            if let Some(tty::ChildEvent::Exited(status)) =
                tty::EventedPty::next_child_event(&mut pty)
            {
                code = Some(status.and_then(|s| s.code()).unwrap_or(0));
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    {
        let mut reaped = lock(&session.reap_guard);
        if code.is_none()
            && session.killed.load(Ordering::SeqCst)
            && !*reaped
            && PtyHandle::signal_force_kill(session.shell_pid)
        {
            state.record_kill_signal();
        }
        *reaped = true;
        drop(pty);
        session.reap_cv.notify_all();
    }
    let code = code.unwrap_or(0);

    session
        .exited_state
        .store(i64::from(code), Ordering::Release);
    let delivered = {
        let mut out = lock(&session.output);
        out.exited = Some(code);
        if let Some(sub) = out.subscriber.take() {
            let (accepted, _) = sub.enqueue(TAG_EXITED, &code.to_be_bytes());
            sub.finish_after_drain();
            accepted
        } else {
            false
        }
    };
    if delivered || session.killed.load(Ordering::SeqCst) {
        lock(&state.sessions).remove(&id);
    }
}
