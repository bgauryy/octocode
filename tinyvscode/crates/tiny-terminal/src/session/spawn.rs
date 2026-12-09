//! Starting a terminal: reattach a live daemon session, boot one in the background, or run the
//! shell in this process.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty;
use anyhow::{Context, Result};

#[cfg(unix)]
use super::local_pty::default_shell_command;
use super::local_pty::{
    inject_cold_history, pty_shell_pid, report_spawn_failure, shell_env, spawn_local_pty_threads,
};
use super::{
    BackendMsg, GridSize, InternalEvent, Listener, SessionState, Shared, Terminal, Waker,
    window_size,
};
#[cfg(unix)]
use crate::daemon;
use crate::image::TerminalImageStore;

/// The shell a terminal starts and where.
struct Launch<'a> {
    cwd: &'a Path,
    restored_scrollback: Option<&'a str>,
    program: Option<(String, Vec<String>)>,
    size: GridSize,
}

/// How the handle reaches its shell: the backend channel, the daemon session (`0` for none)
/// and whether closing the handle ends the shell.
struct Backend {
    tx: Sender<BackendMsg>,
    daemon_id: Arc<AtomicU64>,
    shell_pid: Arc<AtomicU32>,
    kill_requested: Arc<AtomicBool>,
    kill_on_drop: bool,
}

/// A new terminal's grid, image store and counters, before its I/O threads start.
struct Parts {
    shared: Shared,
    events: Receiver<InternalEvent>,
    output_seq: Arc<AtomicU64>,
    unread_woke: Arc<AtomicBool>,
}

impl Parts {
    fn new(size: GridSize, scrollback: usize, wake: Waker) -> Self {
        let (ev_tx, events) = channel();
        let visible = Arc::new(AtomicBool::new(true));
        let output_seq = Arc::new(AtomicU64::new(0));
        let unread_woke = Arc::new(AtomicBool::new(false));
        let replaying = Arc::new(AtomicBool::new(false));
        let sync_gate = super::sync_gate::SyncGate::new();
        let listener = Listener {
            events: ev_tx.clone(),
            wake: Arc::clone(&wake),
            visible: Arc::clone(&visible),
            output_seq: Arc::clone(&output_seq),
            unread_woke: Arc::clone(&unread_woke),
            replaying: Arc::clone(&replaying),
            sync_gate: Arc::clone(&sync_gate),
        };
        let config = Config {
            scrolling_history: scrollback,
            ..Config::default()
        };
        let shared = Shared {
            term: Arc::new(FairMutex::new(Term::new(config, &size, listener))),
            images: Arc::new(Mutex::new(TerminalImageStore::new())),
            cell_pixels: Arc::new(Mutex::new((8u16, 16u16))),
            events: ev_tx,
            visible,
            unread_woke: Arc::clone(&unread_woke),
            replaying,
            output_seq: Arc::clone(&output_seq),
            sync_gate,
            wake,
        };
        Self {
            shared,
            events,
            output_seq,
            unread_woke,
        }
    }

    /// The handle over these parts. `exited` and `foreground_process` are what a reattached
    /// session already reports.
    fn into_terminal(
        self,
        launch: &Launch<'_>,
        backend: Backend,
        exited: bool,
        foreground_process: Option<String>,
    ) -> Terminal {
        Terminal {
            term: self.shared.term,
            images: self.shared.images,
            backend_tx: backend.tx,
            events: self.events,
            size: launch.size,
            cell_pixels: self.shared.cell_pixels,
            state: if exited {
                SessionState::Exited
            } else {
                SessionState::Running
            },
            spawn_error: None,
            visible: self.shared.visible,
            output_seq: self.output_seq,
            layout_epoch: AtomicU64::new(0),
            selection_epoch: AtomicU64::new(0),
            sync_gate: self.shared.sync_gate,
            unread_woke: self.unread_woke,
            seen_output_seq: 0,
            bell: false,
            clipboard_out: None,
            osc_title: None,
            foreground_process,
            cwd: launch.cwd.to_path_buf(),
            daemon_id: backend.daemon_id,
            shell_pid: backend.shell_pid,
            kill_requested: backend.kill_requested,
            kill_on_drop: backend.kill_on_drop,
        }
    }
}

impl Terminal {
    /// Starts an in-process shell (or `program`) in `cwd`, keeping `scrollback` lines.
    pub fn spawn(
        cwd: &Path,
        program: Option<(String, Vec<String>)>,
        size: GridSize,
        wake: Waker,
        scrollback: usize,
        socket: Option<&Path>,
    ) -> Result<Self> {
        let launch = Launch {
            cwd,
            restored_scrollback: None,
            program,
            size,
        };
        Self::spawn_internal(None, 0, &launch, wake, scrollback, socket)
    }

    /// Starts or reattaches a persistent terminal backed by `tinyeditor --pty-daemon` when
    /// available, falling back to an in-process PTY (plus `restored_scrollback` cold history)
    /// when no live daemon session matches `saved_id`.
    #[expect(
        clippy::too_many_arguments,
        reason = "the app's call site names each part of a restored terminal"
    )]
    pub fn spawn_persistent(
        home: &Path,
        folder: &Path,
        cwd: &Path,
        saved_id: u64,
        restored_scrollback: Option<&str>,
        program: Option<(String, Vec<String>)>,
        size: GridSize,
        wake: Waker,
        scrollback: usize,
        socket: Option<&Path>,
    ) -> Result<Self> {
        let start_cwd = if cwd.is_dir() { cwd } else { folder };
        let launch = Launch {
            cwd: start_cwd,
            restored_scrollback,
            program,
            size,
        };
        Self::spawn_internal(Some(home), saved_id, &launch, wake, scrollback, socket)
    }

    fn spawn_internal(
        daemon_home: Option<&Path>,
        saved_id: u64,
        launch: &Launch<'_>,
        wake: Waker,
        scrollback: usize,
        socket: Option<&Path>,
    ) -> Result<Self> {
        let parts = Parts::new(launch.size, scrollback, wake);
        let env = shell_env(socket);

        // 1. Try instant daemon reattach (`<0.2 ms`) if a daemon socket is already listening,
        // or spawn `--pty-daemon` asynchronously on a background thread so frame 1 takes `0 ms`.
        #[cfg(unix)]
        if let Some(home) = daemon_home {
            if let Some(attached) = try_attach(home, saved_id, launch.size) {
                return Ok(Self::adopt(home, attached, parts, launch));
            }
            return Ok(Self::boot_daemon(home, parts, launch, env));
        }
        #[cfg(not(unix))]
        let _ = (daemon_home, saved_id);

        // 2. Direct in-process PTY fallback (tests, non-Unix, or one-shot task commands).
        Self::spawn_local(parts, launch, env)
    }

    /// Serves a live daemon session that `try_attach` found.
    #[cfg(unix)]
    fn adopt(
        home: &Path,
        attached: daemon::AttachedDaemonPty,
        parts: Parts,
        launch: &Launch<'_>,
    ) -> Self {
        let (backend_tx, backend_rx) = channel::<BackendMsg>();
        let daemon_id = Arc::new(AtomicU64::new(attached.id));
        let shell_pid = Arc::new(AtomicU32::new(attached.shell_pid));
        let initial_fg = attached.initial_fg_proc.clone();
        let initial_exited = attached.initial_exited.is_some();
        Self::start_daemon_pump(
            attached,
            home.to_path_buf(),
            Arc::clone(&daemon_id),
            parts.shared.clone(),
            backend_tx.clone(),
            backend_rx,
        );
        let backend = Backend {
            tx: backend_tx,
            daemon_id,
            shell_pid,
            kill_requested: Arc::new(AtomicBool::new(false)),
            kill_on_drop: false,
        };
        parts.into_terminal(launch, backend, initial_exited, initial_fg)
    }

    /// Starts a daemon session on a background thread, or an in-process PTY when the daemon
    /// cannot start (e.g. a test binary). The handle is usable at once.
    #[cfg(unix)]
    fn boot_daemon(
        home: &Path,
        parts: Parts,
        launch: &Launch<'_>,
        env_vec: Vec<(String, String)>,
    ) -> Self {
        if let Some(history) = launch.restored_scrollback {
            inject_cold_history(&parts.shared, history);
        }
        let (backend_tx, backend_rx) = channel::<BackendMsg>();
        let daemon_id = Arc::new(AtomicU64::new(0));
        let shell_pid = Arc::new(AtomicU32::new(0));
        let kill_requested = Arc::new(AtomicBool::new(false));
        let daemon_id_bg = Arc::clone(&daemon_id);
        let shell_pid_bg = Arc::clone(&shell_pid);
        let kill_req_bg = Arc::clone(&kill_requested);
        let home_bg = home.to_path_buf();
        let cwd_bg = launch.cwd.to_path_buf();
        let shared_bg = parts.shared.clone();
        let tx_bg = backend_tx.clone();
        let program = launch.program.clone();
        let size = launch.size;

        let _ = std::thread::Builder::new()
            .name("daemon-pty-boot".into())
            .spawn(move || {
                if kill_req_bg.load(Ordering::Acquire) {
                    return;
                }
                let mut daemon_env = env_vec;
                let (prog, args) =
                    super::shell_shim::resolve_shell(&home_bg, program, &mut daemon_env)
                        .unwrap_or_else(default_shell_command);
                let spec = daemon::SpawnSpec {
                    cwd: cwd_bg.clone(),
                    program: prog,
                    args,
                    env: daemon_env,
                    cols: size.columns,
                    lines: size.lines,
                    cell_width: 8,
                    cell_height: 16,
                };
                if let Ok(stream) = daemon::connect_or_spawn(&home_bg) {
                    match daemon::spawn_via_socket(stream, &spec) {
                        Ok(attached) => {
                            let id = attached.id;
                            daemon_id_bg.store(id, Ordering::Release);
                            shell_pid_bg.store(attached.shell_pid, Ordering::Release);
                            if kill_req_bg.load(Ordering::Acquire) {
                                daemon::kill_session(&home_bg, id);
                                return;
                            }
                            Self::start_daemon_pump(
                                attached,
                                home_bg,
                                daemon_id_bg,
                                shared_bg,
                                tx_bg,
                                backend_rx,
                            );
                        }
                        Err(err) => report_spawn_failure(&shared_bg, &spec.program, &err),
                    }
                    return;
                }
                if kill_req_bg.load(Ordering::Acquire) {
                    return;
                }
                // Fallback to in-process PTY if daemon cannot be started (e.g. test binary).
                let fallback_prog = spec.program.clone();
                let env_map: HashMap<String, String> = spec.env.into_iter().collect();
                let options = tty::Options {
                    shell: Some(tty::Shell::new(spec.program, spec.args)),
                    working_directory: Some(cwd_bg),
                    drain_on_exit: true,
                    env: env_map,
                };
                match tty::new(&options, window_size(size, (8, 16)), 0) {
                    Ok(pty) => {
                        shell_pid_bg.store(pty_shell_pid(&pty), Ordering::Release);
                        if let Err(err) =
                            spawn_local_pty_threads(pty, shared_bg.clone(), backend_rx)
                        {
                            report_spawn_failure(&shared_bg, &fallback_prog, &err);
                        }
                    }
                    Err(err) => report_spawn_failure(&shared_bg, &fallback_prog, &err),
                }
            });

        let backend = Backend {
            tx: backend_tx,
            daemon_id,
            shell_pid,
            kill_requested,
            kill_on_drop: false,
        };
        parts.into_terminal(launch, backend, false, None)
    }

    /// Runs the shell in this process; closing the handle ends it.
    fn spawn_local(
        parts: Parts,
        launch: &Launch<'_>,
        mut env_vec: Vec<(String, String)>,
    ) -> Result<Self> {
        if let Some(history) = launch.restored_scrollback {
            inject_cold_history(&parts.shared, history);
        }

        let shim_home = tiny_config::home();
        let shell =
            super::shell_shim::resolve_shell(&shim_home, launch.program.clone(), &mut env_vec)
                .map(|(prog, args)| tty::Shell::new(prog, args));
        let env_map: HashMap<String, String> = env_vec.into_iter().collect();
        let options = tty::Options {
            shell,
            working_directory: Some(launch.cwd.to_owned()),
            drain_on_exit: true,
            env: env_map,
            #[cfg(target_os = "windows")]
            escape_args: true,
        };
        let pty = tty::new(&options, window_size(launch.size, (8, 16)), 0)
            .context("could not open a pseudo terminal")?;
        let pid = pty_shell_pid(&pty);

        let (backend_tx, backend_rx) = channel();
        spawn_local_pty_threads(pty, parts.shared.clone(), backend_rx)?;

        let backend = Backend {
            tx: backend_tx,
            daemon_id: Arc::new(AtomicU64::new(0)),
            shell_pid: Arc::new(AtomicU32::new(pid)),
            kill_requested: Arc::new(AtomicBool::new(false)),
            kill_on_drop: true,
        };
        Ok(parts.into_terminal(launch, backend, false, None))
    }
}

/// The live daemon session `saved_id`, when a daemon is already listening and still has it.
#[cfg(unix)]
fn try_attach(home: &Path, saved_id: u64, size: GridSize) -> Option<daemon::AttachedDaemonPty> {
    if saved_id == 0 {
        return None;
    }
    let stream = daemon::try_connect(home)?;
    daemon::attach_via_socket(stream, saved_id, size.columns, size.lines, 8, 16)
        .ok()
        .flatten()
}
