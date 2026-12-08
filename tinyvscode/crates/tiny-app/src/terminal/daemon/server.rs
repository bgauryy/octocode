//! The daemon process: its socket, its sessions, and one thread per connected window.

use std::collections::{HashMap, VecDeque};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::tty;
use anyhow::{Context, Result, bail};

use super::client::ping_socket;
use super::session::{
    EXITED_NONE, SessionOutput, SessionShared, apply_winsize, lock, pump_client_inputs,
    spawn_pty_reader,
};
use super::socket_path;
use super::subscriber::{Subscriber, encode_wire_frame};
use super::wire::{
    DaemonSessionInfo, TAG_ATTACH, TAG_ERROR, TAG_KILL, TAG_KILLED, TAG_LIST, TAG_NOT_FOUND,
    TAG_PING, TAG_PONG, TAG_READY, TAG_SESSIONS, TAG_SPAWN, encode_ready, encode_sessions, get_str,
    get_u16, get_u32, get_u64, read_frame, write_frame,
};

/// Idle grace period before an empty daemon (`0` sessions and `0` clients) exits cleanly.
const EMPTY_SHUTDOWN_GRACE: Duration = Duration::from_secs(3);

pub(super) struct DaemonState {
    pub(super) sessions: Mutex<HashMap<u64, Arc<SessionShared>>>,
    active_clients: AtomicU64,
    next_id: AtomicU64,
    next_attach_gen: AtomicU64,
    shutdown: AtomicBool,
}

impl DaemonState {
    fn new() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1, |d| (d.as_secs() << 16) ^ u64::from(std::process::id()));
        Self {
            sessions: Mutex::new(HashMap::new()),
            active_clients: AtomicU64::new(0),
            next_id: AtomicU64::new(seed.max(1)),
            next_attach_gen: AtomicU64::new(1),
            shutdown: AtomicBool::new(false),
        }
    }
}

#[cold]
pub fn run_daemon(home: &Path) -> Result<()> {
    let sock = socket_path(home);
    run_daemon_at(&sock, None)
}

/// A daemon serving `sock` on a thread of the test process, stopped on drop.
#[cfg(test)]
pub(super) struct InProcessDaemon {
    sock: PathBuf,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

#[cfg(test)]
impl InProcessDaemon {
    pub(super) fn start(sock: PathBuf) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let sock_bg = sock.clone();
        if let Some(parent) = sock.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock)?;
        let join = std::thread::Builder::new()
            .name("test-pty-daemon".into())
            .spawn(move || serve_listener(&listener, &sock_bg, Some(&stop_bg)))?;
        Ok(Self {
            sock,
            stop,
            join: Some(join),
        })
    }
}

#[cfg(test)]
impl Drop for InProcessDaemon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = UnixStream::connect(&self.sock);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        let _ = std::fs::remove_file(&self.sock);
    }
}

#[cold]
fn run_daemon_at(sock: &Path, external_stop: Option<&AtomicBool>) -> Result<()> {
    let run_dir = sock
        .parent()
        .context("daemon socket has no parent folder")?;
    std::fs::create_dir_all(run_dir)?;
    let _ = std::fs::set_permissions(run_dir, std::fs::Permissions::from_mode(0o700));

    if sock.exists() {
        if ping_socket(sock).is_ok() {
            return Ok(());
        }
        let _ = std::fs::remove_file(sock);
    }

    let listener =
        UnixListener::bind(sock).with_context(|| format!("could not bind {}", sock.display()))?;
    let _ = std::fs::set_permissions(sock, std::fs::Permissions::from_mode(0o600));
    serve_listener(&listener, sock, external_stop);
    Ok(())
}

#[cold]
fn serve_listener(listener: &UnixListener, sock: &Path, external_stop: Option<&AtomicBool>) {
    let standalone = external_stop.is_none();
    let state = Arc::new(DaemonState::new());
    if standalone {
        maybe_schedule_idle_exit(&state, sock);
    }

    for incoming in listener.incoming() {
        if state.shutdown.load(Ordering::SeqCst)
            || external_stop.is_some_and(|s| s.load(Ordering::SeqCst))
        {
            break;
        }
        let Ok(stream) = incoming else {
            continue;
        };
        state.active_clients.fetch_add(1, Ordering::SeqCst);
        let state_cl = Arc::clone(&state);
        let sock_cl = sock.to_path_buf();
        let _ = std::thread::Builder::new()
            .name("pty-daemon-client".into())
            .spawn(move || {
                let _ = handle_client(stream, &state_cl);
                state_cl.active_clients.fetch_sub(1, Ordering::SeqCst);
                if standalone {
                    maybe_schedule_idle_exit(&state_cl, &sock_cl);
                }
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
                let _ = UnixStream::connect(&sock_cl);
            }
        });
}

#[cold]
fn handle_client(mut stream: UnixStream, state: &Arc<DaemonState>) -> Result<()> {
    let (tag, payload) = read_frame(&mut stream)?;
    match tag {
        TAG_PING => {
            write_frame(&mut stream, TAG_PONG, &[])?;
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
fn handle_list(stream: &mut UnixStream, state: &DaemonState) -> Result<()> {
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
fn handle_kill(stream: &mut UnixStream, payload: &[u8], state: &DaemonState) -> Result<()> {
    let mut cur = 0;
    let Some(id) = get_u64(payload, &mut cur) else {
        bail!("bad kill payload");
    };
    let removed = state.sessions.lock().ok().and_then(|mut m| m.remove(&id));
    if let Some(sess) = removed {
        sess.killed.store(true, Ordering::SeqCst);
        sess.abort_subscriber();
        if sess.shell_pid > 1 {
            let pgrp = format!("-{}", sess.shell_pid);
            let pid = sess.shell_pid.to_string();
            let _ = std::process::Command::new("/bin/kill")
                .args(["-HUP", "--", &pgrp, &pid])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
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
fn handle_spawn(stream: &mut UnixStream, payload: &[u8], state: &Arc<DaemonState>) -> Result<()> {
    let (options, win) = spawn_request(payload)?;
    let id = state.next_id.fetch_add(1, Ordering::Relaxed);
    let pty = match tty::new(&options, win, id) {
        Ok(p) => p,
        Err(err) => {
            write_frame(stream, TAG_ERROR, err.to_string().as_bytes())?;
            return Ok(());
        }
    };
    if let Ok(flags) = rustix::fs::fcntl_getfl(pty.file()) {
        let _ = rustix::fs::fcntl_setfl(pty.file(), flags - rustix::fs::OFlags::NONBLOCK);
    }
    let shell_pid = pty.child().id();
    let pty_writer = pty.file().try_clone()?;
    let pty_ctrl = pty.file().try_clone()?;
    let out_clone = stream.try_clone()?;
    let generation = state.next_attach_gen.fetch_add(1, Ordering::Relaxed).max(1);
    let attached_gen = Arc::new(AtomicU64::new(generation));
    let sub = Subscriber::create(id, generation, out_clone, Arc::clone(&attached_gen))?;
    let ready_frame = encode_wire_frame(TAG_READY, &encode_ready(id, shell_pid, None, None, &[]));
    let _ = sub.enqueue_raw_frame(ready_frame);

    let session = Arc::new(SessionShared {
        shell_pid,
        pty_writer: Mutex::new(pty_writer),
        pty_ctrl,
        output: Mutex::new(SessionOutput {
            replay: VecDeque::new(),
            fg_proc: None,
            exited: None,
            subscriber: Some(sub),
        }),
        attached_gen,
        exited_state: AtomicI64::new(EXITED_NONE),
        killed: AtomicBool::new(false),
    });
    lock(&state.sessions).insert(id, Arc::clone(&session));

    spawn_pty_reader(id, pty, Arc::clone(&session), Arc::clone(state));
    pump_client_inputs(stream, &session, generation);
    Ok(())
}

/// Hands a running session to a window through a single ordered subscriber queue so `TAG_READY`
/// and subsequent live output never race or interleave.
fn handle_attach(stream: &mut UnixStream, payload: &[u8], state: &DaemonState) -> Result<()> {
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
    apply_winsize(&session.pty_ctrl, cols, lines, cell_width, cell_height);

    let out_clone = stream.try_clone()?;
    let generation = state.next_attach_gen.fetch_add(1, Ordering::Relaxed).max(1);
    let new_sub = Subscriber::create(id, generation, out_clone, Arc::clone(&session.attached_gen))?;

    let (prev_sub, exited_ready) = {
        let mut out = lock(&session.output);
        let prev = out.subscriber.take();
        let (s1, s2) = out.replay.as_slices();
        let replay_vec = [s1, s2].concat();
        let ready = encode_ready(
            id,
            session.shell_pid,
            out.fg_proc.as_deref(),
            out.exited,
            &replay_vec,
        );
        if out.exited.is_some() {
            session.attached_gen.store(0, Ordering::Release);
            (prev, Some(ready))
        } else {
            let _ = new_sub.enqueue_raw_frame(encode_wire_frame(TAG_READY, &ready));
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
