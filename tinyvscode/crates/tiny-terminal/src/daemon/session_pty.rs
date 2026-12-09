//! Platform PTY I/O backend for `--pty-daemon`: direct blocking `File` + `rustix` termios on
//! Unix, and channel-driven `ConPTY` (`alacritty_terminal::tty::Pty`) on Windows.

#[cfg(unix)]
use std::fs::File;
use std::io::{Read, Write};
use std::sync::Arc;
#[cfg(unix)]
use std::sync::Mutex;
use std::sync::atomic::Ordering;
#[cfg(not(unix))]
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

#[cfg(not(unix))]
use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::tty;
use anyhow::Result;
#[cfg(unix)]
use rustix::termios::Winsize;

use super::server::DaemonState;
#[cfg(unix)]
use super::session::lock;
use super::session::{SessionShared, deliver_pty_chunk, finish_session};
#[cfg(unix)]
use super::wire::TAG_FG_PROC;

#[cfg(not(unix))]
pub(super) enum PtyCommand {
    Input(Vec<u8>),
    Resize(WindowSize),
    Kill,
}

#[cfg(unix)]
pub(super) struct PtyHandle {
    writer: Mutex<File>,
    ctrl: File,
}

#[cfg(not(unix))]
pub(super) struct PtyHandle {
    tx: Sender<PtyCommand>,
}

#[cfg(unix)]
pub(super) type ReaderInit = ();

#[cfg(not(unix))]
pub(super) type ReaderInit = Receiver<PtyCommand>;

impl PtyHandle {
    pub(super) fn write_input(&self, bytes: &[u8]) {
        #[cfg(unix)]
        if let Ok(mut w) = self.writer.lock() {
            let _ = w.write_all(bytes);
            let _ = w.flush();
        }
        #[cfg(not(unix))]
        let _ = self.tx.send(PtyCommand::Input(bytes.to_vec()));
    }

    pub(super) fn resize(&self, cols: u16, lines: u16, cell_w: u16, cell_h: u16) {
        #[cfg(unix)]
        {
            let cols = cols.max(2);
            let lines = lines.max(2);
            let ws = Winsize {
                ws_row: lines,
                ws_col: cols,
                ws_xpixel: cols.saturating_mul(cell_w.max(1)),
                ws_ypixel: lines.saturating_mul(cell_h.max(1)),
            };
            let _ = rustix::termios::tcsetwinsize(&self.ctrl, ws);
        }
        #[cfg(not(unix))]
        let _ = self.tx.send(PtyCommand::Resize(WindowSize {
            num_lines: lines.max(2),
            num_cols: cols.max(2),
            cell_width: cell_w.max(1),
            cell_height: cell_h.max(1),
        }));
    }

    #[cfg_attr(
        unix,
        expect(
            clippy::unused_self,
            reason = "Windows sends PtyCommand::Kill over self.tx"
        )
    )]
    pub(super) fn signal_hangup(&self, shell_pid: u32) -> bool {
        #[cfg(unix)]
        {
            if shell_pid <= 1 {
                return false;
            }
            let pgrp = format!("-{shell_pid}");
            let pid = shell_pid.to_string();
            let _ = std::process::Command::new("/bin/kill")
                .args(["-HUP", "--", &pgrp, &pid])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            true
        }
        #[cfg(not(unix))]
        {
            let _ = self.tx.send(PtyCommand::Kill);
            if shell_pid <= 1 {
                return false;
            }
            let pid = shell_pid.to_string();
            let _ = std::process::Command::new("taskkill")
                .args(["/PID", &pid, "/T", "/F"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            true
        }
    }

    #[cfg_attr(
        all(unix, not(unix)),
        expect(clippy::unused_self, reason = "method tied to PtyHandle")
    )]
    pub(super) fn signal_force_kill(shell_pid: u32) -> bool {
        #[cfg(unix)]
        {
            if shell_pid <= 1 {
                return false;
            }
            let pgrp = format!("-{shell_pid}");
            let pid = shell_pid.to_string();
            let _ = std::process::Command::new("/bin/kill")
                .args(["-KILL", "--", &pgrp, &pid])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            true
        }
        #[cfg(not(unix))]
        {
            let _ = shell_pid;
            false
        }
    }
}

/// Extracts the child PID and builds the platform [`PtyHandle`] + reader initializer.
#[cold]
pub(super) fn prepare_pty(pty: &tty::Pty) -> Result<(u32, PtyHandle, ReaderInit)> {
    #[cfg(unix)]
    {
        if let Ok(flags) = rustix::fs::fcntl_getfl(pty.file()) {
            let _ = rustix::fs::fcntl_setfl(pty.file(), flags - rustix::fs::OFlags::NONBLOCK);
        }
        let shell_pid = pty.child().id();
        let handle = PtyHandle {
            writer: Mutex::new(pty.file().try_clone()?),
            ctrl: pty.file().try_clone()?,
        };
        Ok((shell_pid, handle, ()))
    }
    #[cfg(not(unix))]
    {
        let shell_pid = pty
            .child_watcher()
            .pid()
            .map_or(0, std::num::NonZeroU32::get);
        let (tx, rx) = mpsc::channel();
        Ok((shell_pid, PtyHandle { tx }, rx))
    }
}

/// Spawns the background PTY reader thread until EOF or kill.
#[cold]
pub(super) fn spawn_pty_reader(
    id: u64,
    pty: tty::Pty,
    reader_init: ReaderInit,
    session: Arc<SessionShared>,
    state: Arc<DaemonState>,
) {
    #[cfg(unix)]
    {
        let () = reader_init;
        spawn_unix_reader(id, pty, session, state);
    }
    #[cfg(not(unix))]
    spawn_windows_reader(id, pty, reader_init, session, state);
}

#[cfg(unix)]
#[cold]
fn spawn_unix_reader(id: u64, pty: tty::Pty, session: Arc<SessionShared>, state: Arc<DaemonState>) {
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
                        let fg_change = super::poll_foreground_pid(
                            &session.pty.ctrl,
                            session.shell_pid,
                            &mut last_fg_pid,
                        );
                        fg_resolver.notify_change(fg_change);
                        deliver_pty_chunk(&session, &buf[..n]);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
            finish_session(id, pty, None, &session, &state);
        });
}

#[cfg(not(unix))]
#[cold]
fn spawn_windows_reader(
    id: u64,
    mut pty: tty::Pty,
    pty_rx: Receiver<PtyCommand>,
    session: Arc<SessionShared>,
    state: Arc<DaemonState>,
) {
    let _ = std::thread::Builder::new()
        .name(format!("pty-daemon-session-{id}"))
        .spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            let mut known_exit = None;
            loop {
                if session.killed.load(Ordering::Relaxed) {
                    break;
                }
                let mut kill_now = false;
                while let Ok(cmd) = pty_rx.try_recv() {
                    if !apply_windows_cmd(&mut pty, cmd) {
                        kill_now = true;
                        break;
                    }
                }
                if kill_now {
                    break;
                }
                match tty::EventedReadWrite::reader(&mut pty).read(&mut buf) {
                    Ok(n) if n > 0 => deliver_pty_chunk(&session, &buf[..n]),
                    Ok(_) => {
                        if let Some(tty::ChildEvent::Exited(status)) =
                            tty::EventedPty::next_child_event(&mut pty)
                        {
                            known_exit = Some(status.and_then(|s| s.code()).unwrap_or(0));
                            break;
                        }
                        if let Ok(cmd) = pty_rx.recv_timeout(Duration::from_millis(5))
                            && !apply_windows_cmd(&mut pty, cmd)
                        {
                            break;
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
            finish_session(id, pty, known_exit, &session, &state);
        });
}

#[cfg(not(unix))]
fn apply_windows_cmd(pty: &mut tty::Pty, cmd: PtyCommand) -> bool {
    match cmd {
        PtyCommand::Input(bytes) => {
            let writer = tty::EventedReadWrite::writer(pty);
            let mut written = 0usize;
            for _ in 0..64 {
                if written >= bytes.len() {
                    break;
                }
                match writer.write(&bytes[written..]) {
                    Ok(0) => std::thread::sleep(Duration::from_millis(1)),
                    Ok(n) => written += n,
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            true
        }
        PtyCommand::Resize(ws) => {
            pty.on_resize(ws);
            true
        }
        PtyCommand::Kill => false,
    }
}
