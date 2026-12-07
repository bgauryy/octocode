//! One daemon session: its PTY, the replay ring a reattaching window gets, and the window that
//! hears its output now.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use alacritty_terminal::tty;
use rustix::termios::Winsize;

use super::foreground::{ForegroundUpdate, inspect_foreground_process};
use super::server::DaemonState;
use super::wire::{
    TAG_DETACH, TAG_EXITED, TAG_FG_PROC, TAG_RAW_INPUT, TAG_RAW_OUTPUT, TAG_RESIZE, read_frame,
    write_frame,
};

/// Maximum raw PTY output bytes buffered per daemon session for instant reattach (`512 KiB`).
const MAX_REPLAY_BYTES: usize = 512 << 10;

pub(super) struct SessionShared {
    pub(super) shell_pid: u32,
    pub(super) pty_writer: Mutex<File>,
    pub(super) pty_ctrl: File,
    pub(super) replay: Mutex<VecDeque<u8>>,
    pub(super) fg_proc: Mutex<Option<String>>,
    pub(super) exited: Mutex<Option<i32>>,
    pub(super) subscriber: Mutex<Option<UnixStream>>,
    pub(super) killed: AtomicBool,
}

/// Locks a daemon mutex. No daemon thread panics while it holds one, so none is poisoned.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .expect("invariant: no daemon thread panics while holding a lock")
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

/// Forwards a window's input and resizes to the session until it detaches or the session ends.
#[cold]
pub(super) fn pump_client_inputs(stream: &mut UnixStream, session: &SessionShared) {
    while let Ok((tag, payload)) = read_frame(stream) {
        if session.killed.load(Ordering::Relaxed) {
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
}

/// Keeps the last [`MAX_REPLAY_BYTES`] of output.
fn remember_output(session: &SessionShared, chunk: &[u8]) {
    let mut ring = lock(&session.replay);
    if chunk.len() >= MAX_REPLAY_BYTES {
        ring.clear();
        ring.extend(chunk[chunk.len() - MAX_REPLAY_BYTES..].iter().copied());
    } else {
        let overflow = (ring.len() + chunk.len()).saturating_sub(MAX_REPLAY_BYTES);
        for _ in 0..overflow {
            ring.pop_front();
        }
        ring.extend(chunk.iter().copied());
    }
}

/// Reads the PTY until it closes or the session is killed: output goes to the replay ring and
/// the window, a foreground change to the window. Then reaps the shell and reports its exit.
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
            let mut buf = [0u8; 16 * 1024];
            let mut last_fg_pid = session.shell_pid;

            loop {
                if session.killed.load(Ordering::Relaxed) {
                    break;
                }
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let chunk = &buf[..n];
                        remember_output(&session, chunk);
                        send_to_subscriber(&session, TAG_RAW_OUTPUT, chunk);

                        if let ForegroundUpdate::Changed(fg) = inspect_foreground_process(
                            &session.pty_ctrl,
                            session.shell_pid,
                            &mut last_fg_pid,
                        ) {
                            let name_bytes = fg.as_deref().unwrap_or("").as_bytes().to_vec();
                            *lock(&session.fg_proc) = fg;
                            send_to_subscriber(&session, TAG_FG_PROC, &name_bytes);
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

/// Reaps the shell (unless killed), records its exit code and tells the window. The session is
/// forgotten once a window heard it, or when it was killed.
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
    // Dropping `pty` sends `SIGHUP` to `child` and calls `child.wait()`.
    drop(pty);
    *lock(&session.exited) = Some(code);

    let had_sub = send_to_subscriber(session, TAG_EXITED, &code.to_be_bytes());
    if had_sub || session.killed.load(Ordering::SeqCst) {
        lock(&state.sessions).remove(&id);
    }
}

fn send_to_subscriber(session: &SessionShared, tag: u8, payload: &[u8]) -> bool {
    let mut guard = lock(&session.subscriber);
    let Some(stream) = guard.as_mut() else {
        return false;
    };
    if write_frame(stream, tag, payload).is_err() {
        *guard = None;
        return false;
    }
    true
}
