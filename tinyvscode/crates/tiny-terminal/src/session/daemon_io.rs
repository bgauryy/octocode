//! The I/O threads of a terminal whose shell lives in the PTY daemon: one reads frames into
//! the grid, one sends input, resizes and the detach or kill.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use alacritty_terminal::vte::ansi::Processor;
use tiny_config::ipc::LocalStream;

use super::feed::process_pty_chunk;
use super::{BackendMsg, InternalEvent, Shared, Terminal};
use crate::daemon;
use crate::image::EscapeScanner;

const DISCONNECTED_BANNER: &[u8] =
    b"\r\n\x1b[2m\xe2\x94\x80\xe2\x94\x80 Disconnected from terminal session \xe2\x94\x80\xe2\x94\x80\x1b[0m\r\n";

struct DaemonReaderCtx {
    initial_replay: Vec<u8>,
    already_exited: bool,
    reader: LocalStream,
    tx_for_replies: Sender<BackendMsg>,
    daemon_id: Arc<AtomicU64>,
    shutting_down: Arc<AtomicBool>,
    disconnected: Arc<AtomicBool>,
    shared: Shared,
}

fn run_daemon_reader(mut ctx: DaemonReaderCtx) {
    let mut scanner = EscapeScanner::new();
    let mut parser = Processor::new();

    if !ctx.initial_replay.is_empty() {
        ctx.shared.replaying.store(true, Ordering::Release);
        process_pty_chunk(
            &ctx.initial_replay,
            &mut scanner,
            &mut parser,
            &ctx.shared,
            &mut |_| {},
        );
        ctx.shared.replaying.store(false, Ordering::Release);
    }

    if ctx.already_exited {
        let _ = ctx.shared.events.send(InternalEvent::Exited);
        (ctx.shared.wake)();
        return;
    }

    let mut saw_exit = false;
    while let Ok(frame) = daemon::read_daemon_frame(&mut ctx.reader) {
        match frame {
            daemon::DaemonFrame::Output(chunk) => {
                process_pty_chunk(
                    &chunk,
                    &mut scanner,
                    &mut parser,
                    &ctx.shared,
                    &mut |reply| {
                        let _ = ctx.tx_for_replies.send(BackendMsg::Input(reply.into()));
                    },
                );
            }
            daemon::DaemonFrame::ForegroundProc(fg) => {
                let _ = ctx.shared.events.send(InternalEvent::ForegroundProc(fg));
                (ctx.shared.wake)();
            }
            daemon::DaemonFrame::Exited => {
                saw_exit = true;
                let _ = ctx.shared.events.send(InternalEvent::Exited);
                (ctx.shared.wake)();
                break;
            }
        }
    }

    if !saw_exit && !ctx.shutting_down.load(Ordering::Acquire) {
        ctx.disconnected.store(true, Ordering::Release);
        ctx.daemon_id.store(0, Ordering::Release);
        process_pty_chunk(
            DISCONNECTED_BANNER,
            &mut scanner,
            &mut parser,
            &ctx.shared,
            &mut |_| {},
        );
        let _ = ctx.shared.events.send(InternalEvent::Disconnected);
        (ctx.shared.wake)();
    }
}

/// How long a write waits on the daemon before the writer looks at its queue again.
const WRITE_POLL: Duration = Duration::from_millis(100);

/// Whether the tab is closing: takes what queued up while a write waited, and looks for the
/// detach or the kill among it.
fn closing(waiting: &mut VecDeque<BackendMsg>, backend_rx: &Receiver<BackendMsg>) -> bool {
    waiting.extend(backend_rx.try_iter());
    waiting
        .iter()
        .any(|msg| matches!(msg, BackendMsg::Detach | BackendMsg::ShutdownAndKill))
}

/// Sends the window's input and resizes to the daemon, in order, then the detach or the kill.
/// The daemon stops reading while the program it feeds does, so a write can wait for as long
/// as that program likes. A tab that closes meanwhile must not wait with it: the write is
/// abandoned, and the kill goes out on a connection of its own.
fn run_daemon_writer(
    id: u64,
    home: &std::path::Path,
    mut writer: daemon::DaemonWriter,
    backend_rx: &Receiver<BackendMsg>,
    shutting_down: &AtomicBool,
    disconnected: &AtomicBool,
) {
    writer.poll_writes(WRITE_POLL);
    // What was taken from the queue while a write waited, still to be handled, in order.
    let mut waiting: VecDeque<BackendMsg> = VecDeque::new();
    // The stream failed or holds part of a frame: nothing more goes through it.
    let mut broken = false;
    while let Some(msg) = waiting.pop_front().or_else(|| backend_rx.recv().ok()) {
        let live = !broken && !disconnected.load(Ordering::Acquire);
        match msg {
            BackendMsg::Input(bytes) if live => {
                broken = !writer.input_until(&bytes, &mut || closing(&mut waiting, backend_rx));
            }
            BackendMsg::Resize(ws) if live => {
                let to = [ws.num_cols, ws.num_lines, ws.cell_width, ws.cell_height];
                broken = !writer.resize_until(to, &mut || closing(&mut waiting, backend_rx));
            }
            BackendMsg::Input(_) | BackendMsg::Resize(_) | BackendMsg::CheckForeground => {}
            BackendMsg::Detach => {
                shutting_down.store(true, Ordering::Release);
                if live {
                    writer.detach();
                } else if broken {
                    writer.close();
                }
                break;
            }
            BackendMsg::ShutdownAndKill => {
                shutting_down.store(true, Ordering::Release);
                if !disconnected.load(Ordering::Acquire) {
                    daemon::kill_session(home, id);
                }
                break;
            }
        }
    }
}

impl Terminal {
    pub(super) fn start_daemon_pump(
        mut attached: daemon::AttachedDaemonPty,
        home: PathBuf,
        daemon_id: Arc<AtomicU64>,
        shared: Shared,
        backend_tx: Sender<BackendMsg>,
        backend_rx: Receiver<BackendMsg>,
    ) {
        let id = attached.id;
        let shutting_down = Arc::new(AtomicBool::new(false));
        let disconnected = Arc::new(AtomicBool::new(false));
        let reader_ctx = DaemonReaderCtx {
            initial_replay: std::mem::take(&mut attached.replay),
            already_exited: attached.initial_exited.is_some(),
            reader: attached.reader,
            tx_for_replies: backend_tx,
            daemon_id,
            shutting_down: Arc::clone(&shutting_down),
            disconnected: Arc::clone(&disconnected),
            shared,
        };
        let _ = std::thread::Builder::new()
            .name(format!("daemon-pty-read-{id}"))
            .spawn(move || run_daemon_reader(reader_ctx));

        let writer_handle = attached.writer;
        let _ = std::thread::Builder::new()
            .name(format!("daemon-pty-write-{id}"))
            .spawn(move || {
                run_daemon_writer(
                    id,
                    &home,
                    writer_handle,
                    &backend_rx,
                    &shutting_down,
                    &disconnected,
                );
            });
    }
}
