//! The daemon process: its socket, its sessions, and one thread per connected window.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::tty;
use anyhow::{Context, Result, bail};
use tiny_config::ipc::{LocalListener, LocalStream};

use super::client::{SocketProbe, probe_socket};
use super::session::{EXITED_NONE, SessionShared, lock, pump_client_inputs, start_session};
use super::socket_path;
use super::subscriber::Subscriber;
use super::wire::{
    DaemonSessionInfo, TAG_ATTACH, TAG_ERROR, TAG_KILL, TAG_KILLED, TAG_LIST, TAG_NOT_FOUND,
    TAG_PING, TAG_PONG, TAG_READY, TAG_SESSIONS, TAG_SPAWN, WIRE_VERSION, encode_ready_slices,
    encode_ready_wire_frame, encode_sessions, get_str, get_u16, get_u32, get_u64, read_frame,
    write_frame,
};

/// Idle grace period before an empty daemon (`0` sessions and `0` clients) exits cleanly.
const EMPTY_SHUTDOWN_GRACE: Duration = Duration::from_secs(3);

pub(super) struct DaemonState {
    pub(super) sessions: Mutex<HashMap<u64, Arc<SessionShared>>>,
    active_clients: AtomicU64,
    next_id: AtomicU64,
    id_store: Option<tiny_config::Store>,
    next_attach_gen: AtomicU64,
    shutdown: AtomicBool,
    #[cfg(test)]
    kill_signals: std::sync::atomic::AtomicU32,
}

impl DaemonState {
    pub(super) fn new() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1, |d| (d.as_secs() << 16) ^ u64::from(std::process::id()));
        Self {
            sessions: Mutex::new(HashMap::new()),
            active_clients: AtomicU64::new(0),
            next_id: AtomicU64::new(seed.max(1)),
            id_store: None,
            next_attach_gen: AtomicU64::new(1),
            shutdown: AtomicBool::new(false),
            #[cfg(test)]
            kill_signals: std::sync::atomic::AtomicU32::new(0),
        }
    }

    pub(super) fn record_kill_signal(&self) {
        #[cfg(test)]
        self.kill_signals.fetch_add(1, Ordering::Relaxed);
        #[cfg(not(test))]
        let _ = self;
    }

    #[cfg(all(test, unix))]
    pub(super) fn kill_signals(&self) -> u32 {
        self.kill_signals.load(Ordering::Acquire)
    }
}

#[cold]
pub fn run_daemon(home: &Path) -> Result<()> {
    #[cfg(unix)]
    let _ = rustix::process::setsid();
    let sock = socket_path(home);
    run_daemon_at(&sock, None, home)
}

/// Exercise standalone socket ownership without starting its process-exit watchdog.
#[cfg(all(test, unix))]
pub(super) fn run_socket_probe_fixture(home: &Path, stop: &AtomicBool) -> Result<()> {
    run_daemon_at(&socket_path(home), Some(stop), home)
}

#[cold]
fn run_daemon_at(sock: &Path, external_stop: Option<&AtomicBool>, home: &Path) -> Result<()> {
    let run_dir = sock
        .parent()
        .context("daemon socket has no parent folder")?;
    std::fs::create_dir_all(run_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(run_dir, std::fs::Permissions::from_mode(0o700));
    }

    if std::fs::symlink_metadata(sock).is_ok() {
        match probe_socket(sock) {
            SocketProbe::LiveResponding => return Ok(()),
            SocketProbe::LiveUnresponsive => {
                bail!(
                    "daemon socket {} is owned by a live process that did not answer ping",
                    sock.display()
                );
            }
            SocketProbe::StaleOrMissing => {
                let _ = std::fs::remove_file(sock);
            }
        }
    }

    let listener =
        LocalListener::bind(sock).with_context(|| format!("could not bind {}", sock.display()))?;
    let mut state = DaemonState::new();
    let (store, _) = tiny_config::Store::open(home)?;
    let floor = store
        .all_persisted_terminal_ids()?
        .into_iter()
        .max()
        .unwrap_or(0);
    state.next_id.fetch_max(floor, Ordering::Relaxed);
    state.id_store = Some(store);
    let state = Arc::new(state);
    serve_listener(&listener, sock, &state, external_stop);
    Ok(())
}

fn should_stop(state: &DaemonState, external_stop: Option<&AtomicBool>) -> bool {
    state.shutdown.load(Ordering::SeqCst) || external_stop.is_some_and(|s| s.load(Ordering::SeqCst))
}

struct ClientGuard {
    state: Arc<DaemonState>,
    sock: PathBuf,
    standalone: bool,
}

impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.state.active_clients.fetch_sub(1, Ordering::SeqCst);
        if self.standalone {
            maybe_schedule_idle_exit(&self.state, &self.sock);
        }
    }
}

#[cold]
pub(super) fn serve_listener(
    listener: &LocalListener,
    sock: &Path,
    state: &Arc<DaemonState>,
    external_stop: Option<&AtomicBool>,
) {
    let standalone = external_stop.is_none();
    if standalone {
        maybe_schedule_idle_exit(state, sock);
    }

    loop {
        if should_stop(state, external_stop) {
            break;
        }
        let Ok(stream) = listener.accept() else {
            if !should_stop(state, external_stop) {
                std::thread::sleep(Duration::from_millis(5));
            }
            continue;
        };
        if should_stop(state, external_stop) {
            break;
        }
        state.active_clients.fetch_add(1, Ordering::SeqCst);
        let guard = ClientGuard {
            state: Arc::clone(state),
            sock: sock.to_path_buf(),
            standalone,
        };
        let _ = std::thread::Builder::new()
            .name("pty-daemon-client".into())
            .spawn(move || {
                let guard = guard;
                let _ = handle_client(stream, &guard.state);
            });
    }

    let _ = std::fs::remove_file(sock);
}

#[cold]
fn maybe_schedule_idle_exit(state: &Arc<DaemonState>, sock: &Path) {
    if state.active_clients.load(Ordering::SeqCst) > 0 {
        return;
    }
    let state_cl = Arc::clone(state);
    let sock_cl = sock.to_path_buf();
    let _ = std::thread::Builder::new()
        .name("pty-daemon-idle-reap".into())
        .spawn(move || {
            std::thread::sleep(EMPTY_SHUTDOWN_GRACE);
            if state_cl.active_clients.load(Ordering::SeqCst) > 0 {
                return;
            }
            let sock_deleted = !sock_cl.exists();
            let is_empty = state_cl.sessions.lock().is_ok_and(|s| s.is_empty());
            if sock_deleted {
                if let Ok(mut map) = state_cl.sessions.lock() {
                    for (_, sess) in map.drain() {
                        sess.killed.store(true, Ordering::SeqCst);
                        sess.abort_subscriber();
                    }
                }
                state_cl.shutdown.store(true, Ordering::SeqCst);
                std::process::exit(0);
            }
            if is_empty && !state_cl.shutdown.swap(true, Ordering::SeqCst) {
                let _ = LocalStream::connect(&sock_cl);
            }
        });
}

#[cold]
fn handle_client(mut stream: LocalStream, state: &Arc<DaemonState>) -> Result<()> {
    let (tag, payload) = read_frame(&mut stream)?;
    match tag {
        TAG_PING => {
            write_frame(&mut stream, TAG_PONG, &[WIRE_VERSION])?;
            Ok(())
        }
        TAG_LIST => handle_list(&mut stream, state),
        TAG_KILL => handle_kill(&mut stream, &payload, state),
        TAG_SPAWN => handle_spawn(&mut stream, &payload, state),
        TAG_ATTACH => handle_attach(&mut stream, &payload, state),
        _ => bail!("unknown daemon request tag {tag}"),
    }
}

/// Reads session status purely from atomic fields so slow/paused subscriber sockets never stall
/// session listing.
fn handle_list(stream: &mut LocalStream, state: &DaemonState) -> Result<()> {
    let mut items: Vec<DaemonSessionInfo> = state
        .sessions
        .lock()
        .map(|map| {
            map.iter()
                .map(|(&id, sess)| {
                    let raw_exit = sess.exited_state.load(Ordering::Acquire);
                    DaemonSessionInfo {
                        id,
                        shell_pid: sess.shell_pid,
                        attached: sess.attached_gen.load(Ordering::Acquire) != 0,
                        exited: (raw_exit != EXITED_NONE)
                            .then(|| i32::try_from(raw_exit).unwrap_or(0)),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    items.sort_by_key(|info| info.id);
    write_frame(stream, TAG_SESSIONS, &encode_sessions(&items))?;
    Ok(())
}

/// Ends a session: disconnects any subscriber and signals its shell process group + leader.
fn handle_kill(stream: &mut LocalStream, payload: &[u8], state: &Arc<DaemonState>) -> Result<()> {
    let mut cur = 0;
    let Some(id) = get_u64(payload, &mut cur) else {
        bail!("bad kill payload");
    };
    let removed = state.sessions.lock().ok().and_then(|mut m| m.remove(&id));
    if let Some(sess) = removed {
        sess.kill_session(state);
    }
    write_frame(stream, TAG_KILLED, &[])?;
    Ok(())
}

/// The PTY options a spawn request asks for: size, folder, program, arguments, environment.
fn spawn_request(payload: &[u8]) -> Result<(tty::Options, WindowSize)> {
    let mut cur = 0;
    let cols = get_u16(payload, &mut cur).unwrap_or(80);
    let lines = get_u16(payload, &mut cur).unwrap_or(24);
    let cell_width = get_u16(payload, &mut cur).unwrap_or(8);
    let cell_height = get_u16(payload, &mut cur).unwrap_or(16);
    let cwd = PathBuf::from(get_str(payload, &mut cur).context("bad cwd")?);
    let program = get_str(payload, &mut cur).context("bad program")?;
    let arg_count = get_u32(payload, &mut cur).unwrap_or(0).min(256) as usize;
    let mut args = Vec::with_capacity(arg_count);
    for _ in 0..arg_count {
        args.push(get_str(payload, &mut cur).context("bad arg")?);
    }
    let env_count = get_u32(payload, &mut cur).unwrap_or(0).min(256) as usize;
    let mut env_map = HashMap::from([("TERM".to_owned(), "xterm-256color".to_owned())]);
    for _ in 0..env_count {
        let k = get_str(payload, &mut cur).context("bad env key")?;
        let v = get_str(payload, &mut cur).context("bad env val")?;
        env_map.insert(k, v);
    }
    let options = tty::Options {
        shell: Some(tty::Shell::new(program, args)),
        working_directory: Some(cwd),
        drain_on_exit: true,
        env: env_map,
        #[cfg(target_os = "windows")]
        escape_args: true,
    };
    let win = WindowSize {
        num_lines: lines.max(2),
        num_cols: cols.max(2),
        cell_width: cell_width.max(1),
        cell_height: cell_height.max(1),
    };
    Ok((options, win))
}

/// Starts a session and serves the window that asked for it until it detaches.
fn handle_spawn(stream: &mut LocalStream, payload: &[u8], state: &Arc<DaemonState>) -> Result<()> {
    let (options, win) = spawn_request(payload)?;
    let candidate = state.next_id.fetch_add(1, Ordering::Relaxed);
    let id = match &state.id_store {
        Some(store) => store.allocate_terminal_id(candidate)?,
        None => candidate,
    };
    let pty = match tty::new(&options, win, id) {
        Ok(p) => p,
        Err(err) => {
            write_frame(stream, TAG_ERROR, err.to_string().as_bytes())?;
            return Ok(());
        }
    };
    let out_clone = stream.try_clone()?;
    let generation = state.next_attach_gen.fetch_add(1, Ordering::Relaxed).max(1);
    let session = start_session(id, pty, out_clone, generation, state)?;
    pump_client_inputs(stream, &session, generation);
    Ok(())
}

/// Hands a running session to a window through a single ordered subscriber queue so `TAG_READY`
/// and subsequent live output never race or interleave.
fn handle_attach(stream: &mut LocalStream, payload: &[u8], state: &Arc<DaemonState>) -> Result<()> {
    let mut cur = 0;
    let Some(id) = get_u64(payload, &mut cur) else {
        bail!("bad attach id");
    };
    let cols = get_u16(payload, &mut cur).unwrap_or(80);
    let lines = get_u16(payload, &mut cur).unwrap_or(24);
    let cell_width = get_u16(payload, &mut cur).unwrap_or(8);
    let cell_height = get_u16(payload, &mut cur).unwrap_or(16);

    let Some(session) = lock(&state.sessions).get(&id).cloned() else {
        write_frame(stream, TAG_NOT_FOUND, &[])?;
        return Ok(());
    };
    session.resize_pty(cols, lines, cell_width, cell_height);

    let out_clone = stream.try_clone()?;
    let generation = state.next_attach_gen.fetch_add(1, Ordering::Relaxed).max(1);
    let new_sub = Subscriber::create(id, generation, out_clone, Arc::clone(&session.attached_gen))?;

    let (prev_sub, exited_ready) = {
        let mut out = lock(&session.output);
        let prev = out.subscriber.take();
        let (s1, s2) = out.replay.as_slices();
        if out.exited.is_some() {
            let ready = encode_ready_slices(
                id,
                session.shell_pid,
                out.fg_proc.as_deref(),
                out.exited,
                s1,
                s2,
            );
            session.attached_gen.store(0, Ordering::Release);
            (prev, Some(ready))
        } else {
            let frame = encode_ready_wire_frame(
                id,
                session.shell_pid,
                out.fg_proc.as_deref(),
                None,
                s1,
                s2,
            );
            let _ = new_sub.enqueue_raw_frame(frame);
            out.subscriber = Some(Arc::clone(&new_sub));
            session.attached_gen.store(generation, Ordering::Release);
            (prev, None)
        }
    };
    if let Some(old) = prev_sub {
        old.abort();
    }
    if let Some(ready) = exited_ready {
        new_sub.abort();
        write_frame(stream, TAG_READY, &ready)?;
        lock(&state.sessions).remove(&id);
        return Ok(());
    }
    pump_client_inputs(stream, &session, generation);
    Ok(())
}
