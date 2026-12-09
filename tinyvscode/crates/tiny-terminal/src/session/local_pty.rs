//! The I/O threads of a shell that runs in this process: a writer that also resizes and checks
//! the foreground process, and a reader that feeds the grid.

#[cfg(unix)]
use std::fs::File;
#[cfg(unix)]
use std::io::{Read, Write};
#[cfg(unix)]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
#[cfg(unix)]
use std::sync::{Arc, Mutex};

use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::Processor;
use anyhow::Result;

#[cfg(unix)]
use super::feed::process_pty_chunk;
use super::{BackendMsg, InternalEvent, Shared};
#[cfg(unix)]
use crate::daemon::{self, ForegroundUpdate};
#[cfg(unix)]
use crate::image::EscapeScanner;

#[cfg(unix)]
pub(super) fn spawn_local_pty_threads(
    pty: tty::Pty,
    shared: Shared,
    backend_rx: Receiver<BackendMsg>,
) -> Result<()> {
    // Clear `O_NONBLOCK` so dedicated reader/writer threads block in the kernel at 0% idle CPU.
    if let Ok(flags) = rustix::fs::fcntl_getfl(pty.file()) {
        let _ = rustix::fs::fcntl_setfl(pty.file(), flags - rustix::fs::OFlags::NONBLOCK);
    }
    let reader = pty.file().try_clone()?;
    let writer = pty.file().try_clone()?;
    let ctrl = pty.file().try_clone()?;
    let reply_writer = pty.file().try_clone()?;
    let shell_pid = pty.child().id();
    let shutting_down = Arc::new(AtomicBool::new(false));
    let shutting_bg = Arc::clone(&shutting_down);
    let ctrl_fg = ctrl.try_clone()?;

    let writer_thread = WriterThread {
        pty,
        writer,
        ctrl: ctrl_fg,
        shell_pid,
        shutting_down,
        shared: shared.clone(),
    };
    let _ = std::thread::Builder::new()
        .name("local-pty-write".into())
        .spawn(move || writer_thread.run(&backend_rx));

    let reader_thread = ReaderThread {
        reader,
        ctrl,
        reply_writer,
        shell_pid,
        shutting_down: shutting_bg,
        shared,
    };
    let _ = std::thread::Builder::new()
        .name("local-pty-read".into())
        .spawn(move || reader_thread.run());

    Ok(())
}

/// Writer + control thread: input, resizes and foreground checks, until detach or kill.
#[cfg(unix)]
struct WriterThread {
    pty: tty::Pty,
    writer: File,
    ctrl: File,
    shell_pid: u32,
    shutting_down: Arc<AtomicBool>,
    shared: Shared,
}

#[cfg(unix)]
impl WriterThread {
    fn run(mut self, backend_rx: &Receiver<BackendMsg>) {
        let mut last_fg = self.shell_pid;
        while let Ok(msg) = backend_rx.recv() {
            match msg {
                BackendMsg::Input(bytes) => {
                    let _ = self.writer.write_all(&bytes);
                    let _ = self.writer.flush();
                }
                BackendMsg::Resize(ws) => {
                    let winsize = rustix::termios::Winsize {
                        ws_row: ws.num_lines.max(1),
                        ws_col: ws.num_cols.max(2),
                        ws_xpixel: ws.num_cols.saturating_mul(ws.cell_width.max(1)),
                        ws_ypixel: ws.num_lines.saturating_mul(ws.cell_height.max(1)),
                    };
                    let _ = rustix::termios::tcsetwinsize(&self.ctrl, winsize);
                }
                BackendMsg::CheckForeground => {
                    if let ForegroundUpdate::Changed(fg) =
                        daemon::inspect_foreground_process(&self.ctrl, self.shell_pid, &mut last_fg)
                    {
                        let _ = self.shared.events.send(InternalEvent::ForegroundProc(fg));
                        (self.shared.wake)();
                    }
                }
                BackendMsg::Detach | BackendMsg::ShutdownAndKill => {
                    self.shutting_down.store(true, Ordering::SeqCst);
                    // Dropping `pty` sends `SIGHUP` to `child` and reaps it via `wait()`.
                    drop(self.pty);
                    break;
                }
            }
        }
    }
}

/// Reader + escape scanner thread: PTY output into the grid, until the PTY closes.
#[cfg(unix)]
struct ReaderThread {
    reader: File,
    ctrl: File,
    reply_writer: File,
    shell_pid: u32,
    shutting_down: Arc<AtomicBool>,
    shared: Shared,
}

#[cfg(unix)]
impl ReaderThread {
    fn run(mut self) {
        let mut scanner = EscapeScanner::new();
        let mut parser = Processor::new();
        let mut buf = [0u8; 16 * 1024];
        let mut last_fg = self.shell_pid;
        let reply_mutex = Mutex::new(self.reply_writer);
        let shared_fg = self.shared.clone();
        let fg_resolver = daemon::ForegroundResolver::spawn(move |fg| {
            let _ = shared_fg.events.send(InternalEvent::ForegroundProc(fg));
            (shared_fg.wake)();
        });

        loop {
            if self.shutting_down.load(Ordering::Relaxed) {
                break;
            }
            match self.reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let replaying = self.shared.replaying.load(Ordering::Acquire);
                    process_pty_chunk(
                        &buf[..n],
                        &mut scanner,
                        &mut parser,
                        &self.shared,
                        &mut |reply| {
                            if !replaying && let Ok(mut w) = reply_mutex.lock() {
                                let _ = w.write_all(&reply);
                                let _ = w.flush();
                            }
                        },
                    );
                    let fg_change =
                        daemon::poll_foreground_pid(&self.ctrl, self.shell_pid, &mut last_fg);
                    fg_resolver.notify_change(fg_change);
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = self.shared.events.send(InternalEvent::Exited);
        (self.shared.wake)();
    }
}

#[cfg(not(unix))]
pub(super) fn spawn_local_pty_threads(
    pty: tty::Pty,
    shared: Shared,
    backend_rx: Receiver<BackendMsg>,
) -> Result<()> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64};

    use alacritty_terminal::event_loop::{EventLoop, Msg};
    use anyhow::Context;

    use super::Listener;

    let listener = Listener {
        events: shared.events,
        wake: shared.wake,
        visible: shared.visible,
        output_seq: Arc::new(AtomicU64::new(0)),
        unread_woke: Arc::new(AtomicBool::new(false)),
        replaying: Arc::new(AtomicBool::new(false)),
        sync_gate: shared.sync_gate,
    };
    let event_loop = EventLoop::new(shared.term, listener, pty, true, false)
        .context("could not start the terminal reader")?;
    let sender = event_loop.channel();
    event_loop.spawn();
    let _ = std::thread::Builder::new()
        .name("win-pty-bridge".into())
        .spawn(move || {
            while let Ok(msg) = backend_rx.recv() {
                match msg {
                    BackendMsg::Input(bytes) => {
                        let _ = sender.send(Msg::Input(bytes));
                    }
                    BackendMsg::Resize(ws) => {
                        let _ = sender.send(Msg::Resize(ws));
                    }
                    BackendMsg::CheckForeground => {}
                    BackendMsg::Detach | BackendMsg::ShutdownAndKill => {
                        let _ = sender.send(Msg::Shutdown);
                        break;
                    }
                }
            }
        });
    Ok(())
}

pub(super) fn shell_env(socket: Option<&std::path::Path>) -> Vec<(String, String)> {
    let mut env_vec = vec![
        ("TERM".to_owned(), "xterm-256color".to_owned()),
        ("COLORTERM".to_owned(), "truecolor".to_owned()),
        ("TERM_PROGRAM".to_owned(), "tinyeditor".to_owned()),
    ];
    if let Some(socket) = socket {
        env_vec.push((
            tiny_config::ipc::socket::SOCKET_ENV.to_owned(),
            socket.to_string_lossy().into_owned(),
        ));
    }
    env_vec
}

pub(super) fn pty_shell_pid(pty: &tty::Pty) -> u32 {
    #[cfg(unix)]
    {
        pty.child().id()
    }
    #[cfg(not(unix))]
    {
        pty.child_watcher()
            .pid()
            .map_or(0, std::num::NonZeroU32::get)
    }
}

pub(super) fn report_spawn_failure(shared: &Shared, program: &str, err: &impl std::fmt::Display) {
    let msg = format!("Could not start shell `{program}`: {err}");
    let banner = format!("\x1b[31m{msg}\x1b[0m\r\n");
    {
        let mut parser: Processor = Processor::new();
        let mut guard = shared.term.lock();
        parser.advance(&mut *guard, banner.as_bytes());
    }
    shared.output_seq.fetch_add(1, Ordering::Relaxed);
    let _ = shared.events.send(InternalEvent::SpawnFailed(msg));
    (shared.wake)();
}

pub(super) fn inject_cold_history(shared: &Shared, history: &str) {
    if history.trim().is_empty() {
        return;
    }
    shared.replaying.store(true, Ordering::Release);
    let mut parser: Processor = Processor::new();
    let mut guard = shared.term.lock();
    for line in history.lines() {
        parser.advance(&mut *guard, line.as_bytes());
        parser.advance(&mut *guard, b"\r\n");
    }
    parser.advance(
        &mut *guard,
        b"\x1b[2m\xe2\x94\x80\xe2\x94\x80 Restored terminal history \xe2\x94\x80\xe2\x94\x80\x1b[0m\r\n",
    );
    drop(guard);
    shared.replaying.store(false, Ordering::Release);
}

#[cfg(unix)]
pub(super) fn default_shell_command() -> (String, Vec<String>) {
    let sh = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "/bin/sh".to_owned());
    (sh, vec!["-l".to_owned()])
}
