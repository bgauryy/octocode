//! The I/O threads of a terminal whose shell lives in the PTY daemon: one reads frames into
//! the grid, one sends input, resizes and the detach or kill.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender};

use alacritty_terminal::vte::ansi::Processor;

use super::feed::process_pty_chunk;
use super::{BackendMsg, InternalEvent, Shared, Terminal};
use crate::terminal::daemon;
use crate::terminal::image::EscapeScanner;

impl Terminal {
    pub(super) fn start_daemon_pump(
        mut attached: daemon::AttachedDaemonPty,
        home: PathBuf,
        shared: Shared,
        backend_tx: Sender<BackendMsg>,
        backend_rx: Receiver<BackendMsg>,
    ) {
        let id = attached.id;
        let initial_replay = std::mem::take(&mut attached.replay);
        let mut reader = attached.reader;
        let tx_for_replies = backend_tx;
        let _ = std::thread::Builder::new()
            .name(format!("daemon-pty-read-{id}"))
            .spawn(move || {
                let mut scanner = EscapeScanner::new();
                let mut parser = Processor::new();

                // Feed historical replay bytes off the UI thread while suppressing stale query
                // replies (`OSC 10/11`, `CSI 6n`, `DECRQM`) so reattaching never injects old
                // answers into the live shell's stdin.
                if !initial_replay.is_empty() {
                    shared.replaying.store(true, Ordering::Relaxed);
                    process_pty_chunk(
                        &initial_replay,
                        &mut scanner,
                        &mut parser,
                        &shared,
                        &mut |_| {},
                    );
                    shared.replaying.store(false, Ordering::Relaxed);
                }

                while let Ok(frame) = daemon::read_daemon_frame(&mut reader) {
                    match frame {
                        daemon::DaemonFrame::Output(chunk) => {
                            process_pty_chunk(
                                &chunk,
                                &mut scanner,
                                &mut parser,
                                &shared,
                                &mut |reply| {
                                    let _ = tx_for_replies.send(BackendMsg::Input(reply.into()));
                                },
                            );
                        }
                        daemon::DaemonFrame::ForegroundProc(fg) => {
                            let _ = shared.events.send(InternalEvent::ForegroundProc(fg));
                            (shared.wake)();
                        }
                        daemon::DaemonFrame::Exited => {
                            let _ = shared.events.send(InternalEvent::Exited);
                            (shared.wake)();
                            break;
                        }
                    }
                }
            });

        let writer_handle = attached.writer;
        let _ = std::thread::Builder::new()
            .name(format!("daemon-pty-write-{id}"))
            .spawn(move || {
                let Ok(dummy_reader) = writer_handle.try_clone() else {
                    return;
                };
                let mut helper = daemon::AttachedDaemonPty {
                    id,
                    shell_pid: 0,
                    initial_fg_proc: None,
                    initial_exited: None,
                    replay: Vec::new(),
                    writer: writer_handle,
                    reader: dummy_reader,
                };
                let _ = &mut helper.reader;
                while let Ok(msg) = backend_rx.recv() {
                    match msg {
                        BackendMsg::Input(bytes) => helper.write_input(&bytes),
                        BackendMsg::Resize(ws) => {
                            helper.resize(ws.num_cols, ws.num_lines, ws.cell_width, ws.cell_height);
                        }
                        BackendMsg::CheckForeground => {}
                        BackendMsg::Detach => {
                            helper.detach();
                            break;
                        }
                        BackendMsg::ShutdownAndKill => {
                            daemon::kill_session(&home, id);
                            break;
                        }
                    }
                }
            });
    }
}
