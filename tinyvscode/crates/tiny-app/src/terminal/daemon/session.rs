//! One daemon session: its PTY, the replay ring a reattaching window gets, and its ordered
//! outbound subscriber queue.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use alacritty_terminal::tty;
use rustix::termios::Winsize;

use super::server::DaemonState;
use super::subscriber::Subscriber;
use super::wire::{
    TAG_DETACH, TAG_EXITED, TAG_FG_PROC, TAG_RAW_INPUT, TAG_RAW_OUTPUT, TAG_RESIZE, read_frame,
};

/// Maximum raw PTY output bytes buffered per daemon session for instant reattach (`512 KiB`).
const MAX_REPLAY_BYTES: usize = 512 << 10;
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
    pub(super) pty_writer: Mutex<File>,
    pub(super) pty_ctrl: File,
    pub(super) output: Mutex<SessionOutput>,
    pub(super) attached_gen: Arc<AtomicU64>,
    pub(super) exited_state: AtomicI64,
    pub(super) killed: AtomicBool,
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
}

/// Locks a daemon mutex. No daemon thread panics while it holds one, so none is poisoned.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn apply_winsize(ctrl: &File, cols: u16, lines: u16, cell_w: u16, cell_h: u16) {
    let cols = cols.max(2);
    let lines = lines.max(2);
    let ws = Winsize {
        ws_row: lines,
        ws_col: cols,
        ws_xpixel: cols.saturating_mul(cell_w.max(1)),
        ws_ypixel: lines.saturating_mul(cell_h.max(1)),
    };
    let _ = rustix::termios::tcsetwinsize(ctrl, ws);
}

/// Forwards a window's input and resizes to the session until it detaches or disconnects, then
/// releases this attachment generation atomically.
#[cold]
pub(super) fn pump_client_inputs(
    stream: &mut UnixStream,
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
            TAG_RAW_INPUT => {
                if let Ok(mut w) = session.pty_writer.lock() {
                    let _ = w.write_all(&payload);
                    let _ = w.flush();
                }
            }
            TAG_RESIZE if payload.len() == 8 => {
                let cols = u16::from_be_bytes([payload[0], payload[1]]);
                let lines = u16::from_be_bytes([payload[2], payload[3]]);
                let cw = u16::from_be_bytes([payload[4], payload[5]]);
                let ch = u16::from_be_bytes([payload[6], payload[7]]);
                apply_winsize(&session.pty_ctrl, cols, lines, cw, ch);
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

/// Reads the PTY until it closes or the session is killed: output goes atomically to the replay
/// ring and active subscriber queue, and foreground changes follow in order.
#[cold]
pub(super) fn spawn_pty_reader(
    id: u64,
    pty: tty::Pty,
    session: Arc<SessionShared>,
    state: Arc<DaemonState>,
) {
    let _ = std::thread::Builder::new()
        .name(format!("pty-daemon-session-{id}"))
        .spawn(move || {
            let Ok(mut reader) = pty.file().try_clone() else {
                return;
            };
            let mut buf = vec![0u8; 64 * 1024];
            let mut last_fg_pid = session.shell_pid;
            let session_fg = Arc::clone(&session);
            let fg_resolver = super::ForegroundResolver::spawn(move |fg| {
                let name_bytes = fg.as_deref().unwrap_or("").as_bytes().to_vec();
                let mut out = lock(&session_fg.output);
                out.fg_proc = fg;
                if let Some(sub) = &out.subscriber {
                    let _ = sub.enqueue(TAG_FG_PROC, &name_bytes);
                }
            });

            loop {
                if session.killed.load(Ordering::Relaxed) {
                    break;
                }
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let chunk = &buf[..n];
                        let fg_change = super::poll_foreground_pid(
                            &session.pty_ctrl,
                            session.shell_pid,
                            &mut last_fg_pid,
                        );
                        fg_resolver.notify_change(fg_change);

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
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
            finish_session(id, pty, &session, &state);
        });
}

/// Reaps the shell (unless killed), records its exit code, and enqueues `TAG_EXITED` after all
/// pending output. Exited sessions with a live subscriber or explicit kill are forgotten.
fn finish_session(id: u64, mut pty: tty::Pty, session: &SessionShared, state: &DaemonState) {
    let mut code = None;
    if !session.killed.load(Ordering::SeqCst) {
        for _ in 0..10 {
            if let Some(tty::ChildEvent::Exited(status)) =
                tty::EventedPty::next_child_event(&mut pty)
            {
                code = Some(status.and_then(|s| s.code()).unwrap_or(0));
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let code = code.unwrap_or(0);
    drop(pty);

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
