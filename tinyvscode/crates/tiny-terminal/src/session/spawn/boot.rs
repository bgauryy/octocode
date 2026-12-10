use super::{
    Arc, AtomicBool, AtomicU32, AtomicU64, Backend, BackendMsg, HashMap, Launch, Ordering, Parts,
    Path, Terminal, channel, daemon, default_shell_command, inject_cold_history, pty_shell_pid,
    report_spawn_failure, spawn_local_pty_threads, tty, window_size,
};

impl Terminal {
    /// Starts a daemon session on a background thread, or an in-process PTY when the daemon
    /// cannot start (e.g. a test binary). The handle is usable at once.
    pub(super) fn boot_daemon(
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
                    super::super::shell_shim::resolve_shell(&home_bg, program, &mut daemon_env)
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
                    #[cfg(target_os = "windows")]
                    escape_args: true,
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
}
