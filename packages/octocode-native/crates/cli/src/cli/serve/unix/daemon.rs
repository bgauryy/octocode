//! The server: `octocode-mcp serve --socket <path>` accepts connections,
//! keeps a runtime per directory and environment, and answers each call.

mod drain;
pub(super) mod request;

use super::super::pool::{
    MAX_CONNECTIONS, MAX_QUEUED_CONNECTIONS, ManagedRuntime, Recent, RuntimeLease,
    default_runtime_capacity,
};
use super::identity::{call_identity, env_digest};
use super::same_dir_form;
use super::sockets::{remove_if_ours, remove_stale_sockets, socket_identity};
use super::startup::Startup;
use super::surface::Surface;
#[cfg(test)]
pub(super) use request::handle;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The server exits after this long without a request. This is what bounds
/// the servers a user has: demand keeps one alive, and one nobody asks
/// (an older build, a finished session) leaves by itself, while a server
/// with calls or recent calls is never stopped by another server starting.
/// Its language servers leave earlier, on the pool's own idle timeout.
pub(super) const IDLE_EXIT: std::time::Duration = std::time::Duration::from_secs(600);

/// Minimum interval between hot-path socket `mtime` touches and sibling
/// socket-directory scans, and the upper bound on the idle-check cadence.
pub(super) const SOCKET_REFRESH: std::time::Duration = std::time::Duration::from_secs(15);

/// Pause after a failed accept (for example EMFILE) so the loop cannot spin.
pub(super) const ACCEPT_BACKOFF: std::time::Duration = std::time::Duration::from_millis(100);

/// Maximum time an accepted connection may stay silent before sending its
/// request header line (`5 s` under `IDLE_EXIT`, clamped to `idle` in tests).
const HEADER_READ_BOUND: std::time::Duration = match SOCKET_REFRESH.checked_div(3) {
    Some(window) => window,
    None => SOCKET_REFRESH,
};

/// `octocode-mcp serve --socket <path>`: answer requests until idle.
pub(in crate::cli) async fn run(socket: &Path) -> u8 {
    octocode_engine::memory::MEMORY.sweep_expired_while_running();
    tokio::task::LocalSet::new()
        .run_until(serve(socket.to_owned(), super::startup::announce))
        .await
}

/// How a server builds a runtime:
/// `ToolRuntime::from_host_with_lsp_pool`, which a test slows down.
pub(super) type Build =
    fn(
        octocode_native::runtime::HostOptions,
        std::sync::Arc<octocode_lsp::pool::LspClientPool>,
    )
        -> Result<octocode_native::runtime::ToolRuntime, octocode_native::runtime::RuntimeError>;

/// A kept runtime's working directory, the surface it answers and the
/// [`env_digest`] of the environment it runs with.
pub(super) type RuntimeKey = (PathBuf, Surface, String);

/// Clock and socket-directory operations [`Daemon::refresh_socket_metadata`]
/// runs; unit tests substitute a deterministic clock and syscall counters.
#[derive(Clone, Copy)]
pub(super) struct SocketOps {
    pub(super) now: fn() -> std::time::Instant,
    pub(super) touch: fn(&Path),
    pub(super) socket_count: fn(&Path) -> usize,
}

impl Default for SocketOps {
    fn default() -> Self {
        Self {
            now: std::time::Instant::now,
            touch: super::sockets::touch,
            socket_count: super::sockets::server_socket_count,
        }
    }
}

#[derive(Clone, Copy)]
enum TouchState {
    /// Next request updates socket `mtime` immediately and enters debounce.
    Due,
    /// Socket was freshly bound at `Instant`: Request #1 observes the fresh
    /// bind `mtime` without an extra `utimes` syscall and arms `Due` so
    /// Request #2 advances `mtime` once before entering the `SOCKET_REFRESH`
    /// debounce window.
    FreshBind(std::time::Instant),
    /// Socket `mtime` was updated at `Instant`; debounce until `SOCKET_REFRESH`.
    TouchedAt(std::time::Instant),
}

/// A server's state: one language-server pool, and the runtimes of the
/// directories and environments it serves.
pub(super) struct Daemon {
    /// The socket this server answers on; its modification time is when it
    /// was last asked ([`touch`](super::sockets::touch)), readable by anything that lists the
    /// socket directory.
    pub(super) socket: PathBuf,
    pub(super) lsp_pool: std::sync::Arc<octocode_lsp::pool::LspClientPool>,
    pub(super) runtimes: std::cell::RefCell<Recent<RuntimeKey, std::sync::Arc<ManagedRuntime>>>,
    draining: std::cell::RefCell<tokio::task::JoinSet<()>>,
    /// One build per key at a time: a call that waited finds it built.
    pub(super) building: octocode_io::flight::KeyedFlight<RuntimeKey, ()>,
    pub(super) build: Build,
    ops: SocketOps,
    touch_state: std::cell::Cell<TouchState>,
    count_refreshed_at: std::cell::Cell<Option<std::time::Instant>>,
    /// A `{"stop": true}` request arrived.
    pub(super) stop: tokio::sync::Notify,
    /// Clients waiting for this server to stop ([`Daemon::wait_for_stop`]).
    stopped: drain::Waiters,
    /// When a call's or a waiting client's connection says it is alive.
    pub(super) pace: super::frames::Pace,
    /// Bounded tool-execution concurrency (`MAX_CONNECTIONS`); `stop` frames bypass it.
    pub(super) exec_slots: std::sync::Arc<tokio::sync::Semaphore>,
    /// The server stopped taking calls ([`serve_on_with_signals`] left its accept loop).
    leaving: tokio::sync::watch::Sender<bool>,
}

impl Daemon {
    pub(super) fn new(socket: PathBuf) -> Self {
        Self::with_build(
            socket,
            octocode_native::runtime::ToolRuntime::from_host_with_lsp_pool,
        )
    }

    pub(super) fn with_build(socket: PathBuf, build: Build) -> Self {
        Self::with_build_and_ops(socket, build, SocketOps::default())
    }

    pub(super) fn with_build_and_ops(socket: PathBuf, build: Build, ops: SocketOps) -> Self {
        Self {
            socket,
            lsp_pool: std::sync::Arc::default(),
            runtimes: std::cell::RefCell::new(Recent::new(default_runtime_capacity())),
            draining: std::cell::RefCell::new(tokio::task::JoinSet::new()),
            building: octocode_io::flight::KeyedFlight::transient(),
            build,
            ops,
            touch_state: std::cell::Cell::new(TouchState::Due),
            count_refreshed_at: std::cell::Cell::new(None),
            stop: tokio::sync::Notify::new(),
            stopped: std::cell::RefCell::default(),
            pace: super::frames::Pace::SERVED,
            exec_slots: std::sync::Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS)),
            leaving: tokio::sync::watch::Sender::new(false),
        }
    }

    /// Record that `self.socket` was just bound and stale sibling sockets were
    /// pruned, seeding the initial sibling count off the request hot path.
    fn note_fresh_bind(&self) {
        let now = (self.ops.now)();
        self.touch_state.set(TouchState::FreshBind(now));
        if let Some(dir) = self.socket.parent() {
            self.lsp_pool
                .share_memory_budget((self.ops.socket_count)(dir));
            self.count_refreshed_at.set(Some(now));
        }
    }

    /// Refresh socket `mtime` and sibling socket count at most once per
    /// [`SOCKET_REFRESH`] window on the single-threaded reactor.
    pub(super) fn refresh_socket_metadata(&self) {
        let now = (self.ops.now)();
        match self.touch_state.get() {
            TouchState::Due => {
                (self.ops.touch)(&self.socket);
                self.touch_state.set(TouchState::TouchedAt(now));
            }
            TouchState::FreshBind(bound_at) => {
                if now.saturating_duration_since(bound_at) >= SOCKET_REFRESH {
                    (self.ops.touch)(&self.socket);
                    self.touch_state.set(TouchState::TouchedAt(now));
                } else {
                    self.touch_state.set(TouchState::Due);
                }
            }
            TouchState::TouchedAt(last) => {
                if now.saturating_duration_since(last) >= SOCKET_REFRESH {
                    (self.ops.touch)(&self.socket);
                    self.touch_state.set(TouchState::TouchedAt(now));
                }
            }
        }
        let count_due = self
            .count_refreshed_at
            .get()
            .is_none_or(|last| now.saturating_duration_since(last) >= SOCKET_REFRESH);
        if count_due && let Some(dir) = self.socket.parent() {
            self.lsp_pool
                .share_memory_budget((self.ops.socket_count)(dir));
            self.count_refreshed_at.set(Some(now));
        }
    }

    fn spawn_drains(&self, evicted: Vec<std::sync::Arc<ManagedRuntime>>) {
        if evicted.is_empty() {
            return;
        }
        let mut draining = self.draining.borrow_mut();
        while draining.try_join_next().is_some() {}
        for old in evicted {
            draining.spawn(async move {
                old.drain_and_close().await;
            });
        }
    }

    /// Completes once the server stops taking calls: a connection that has
    /// sent no request by then has no call to drain.
    pub(super) async fn leaving(&self) {
        let mut leaving = self.leaving.subscribe();
        let _ = leaving.wait_for(|leaving| *leaving).await;
    }

    /// The runtime lease for a call of `surface` from `cwd` with `env` under
    /// `identity`: the kept one when its identity is the call's, else a new
    /// one built as that surface started in `cwd` with `env` would be.
    /// `Err` (the reason) when even that one differs.
    pub(super) async fn runtime_for(
        &self,
        surface: Surface,
        cwd: &Path,
        env: BTreeMap<String, String>,
        identity: &str,
    ) -> Result<RuntimeLease, String> {
        let key = (same_dir_form(cwd), surface, env_digest(&env));
        // Fast-path: return a warm lease whose identity matches without
        // serializing concurrent warm requests on `KeyedFlight`.
        {
            let mut runtimes = self.runtimes.borrow_mut();
            if let Some(managed) = runtimes.get(&key)
                && managed.identity() == identity
                && let Some(lease) = managed.try_lease()
            {
                return Ok(lease);
            }
        }
        loop {
            let ticket = self.building.join(key.clone());
            let _turn = ticket.turn().await;
            let expired = {
                let mut runtimes = self.runtimes.borrow_mut();
                if let Some(managed) = runtimes.get(&key)
                    && managed.identity() == identity
                    && let Some(lease) = managed.try_lease()
                {
                    return Ok(lease);
                }
                runtimes.expire((self.ops.now)())
            };
            self.spawn_drains(expired);

            let host = octocode_native::runtime::HostOptions {
                cwd: Some(key.0.clone()),
                env: Some(env.clone()),
                ..surface.host()
            };
            let (build, pool) = (self.build, std::sync::Arc::clone(&self.lsp_pool));
            // Off this thread, which serves every connection: a build reads the
            // config files and may run the daily cache sweep.
            let not_started = "its runtime for this directory did not start";
            let runtime = tokio::task::spawn_blocking(move || build(host, pool))
                .await
                .map_err(|_| not_started.to_owned())?
                .map_err(|error| format!("{not_started}: {}", error.message))?;
            crate::cli::keep_facts_for(&runtime);
            let built = call_identity(runtime.config());
            if built != identity {
                runtime.close().await;
                return Err("it runs under another configuration than this call".into());
            }
            let managed = ManagedRuntime::with_identity(runtime, built);
            // An evicted runtime suspends on `Notify` until its last active
            // `RuntimeLease` drops; the language servers stay in `lsp_pool`.
            let Some(lease) = managed.try_lease() else {
                continue;
            };
            let evicted = self.runtimes.borrow_mut().insert_all(key, managed);
            self.spawn_drains(evicted);
            return Ok(lease);
        }
    }
}

/// Claim the socket, `announce` the [`Startup`] outcome (on the startup
/// channel: [`super::startup::announce`]), and serve when this server owns
/// it. Exit code 1 when it cannot serve; 0 after serving, or when another
/// server answers on the socket.
pub(super) async fn serve(socket: PathBuf, announce: impl FnOnce(&Startup) -> bool) -> u8 {
    let claimed = claim(&socket).and_then(|claimed| {
        let ClaimedSocket {
            listener,
            identity: ours,
            lock,
        } = claimed;
        match listener
            .set_nonblocking(true)
            .and_then(|()| tokio::net::UnixListener::from_std(listener))
        {
            Ok(listener) => Ok((listener, ours, lock)),
            Err(error) => {
                remove_if_ours(&socket, ours);
                lock.cleanup();
                Err(Startup::Unavailable(format!(
                    "cannot listen on {}: {error}",
                    socket.display()
                )))
            }
        }
    });
    let (listener, ours, lock) = match claimed {
        Ok(claimed) => claimed,
        Err(outcome) => {
            let _ = announce(&outcome);
            return u8::from(outcome != Startup::Existing);
        }
    };
    // Install stop-signal handlers before announcing Ready: a caller that
    // sends SIGTERM or SIGHUP as soon as it reads Ready must reach this
    // handler rather than the default signal disposition.
    let signals = Signals::register();
    // Ready only once the client took it: a server whose client is gone
    // leaves before it reads a call.
    if !announce(&Startup::Ready) {
        remove_if_ours(&socket, ours);
        lock.cleanup();
        return 1;
    }
    remove_stale_sockets(&socket);
    let daemon = std::rc::Rc::new(Daemon::new(socket.clone()));
    daemon.note_fresh_bind();
    // Remove the socket and release `<socket>.lock` together while still ours.
    serve_on_with_signals(listener, &daemon, IDLE_EXIT, signals, move || {
        remove_if_ours(&socket, ours);
        lock.cleanup();
        drop(lock);
    })
    .await;
    shut_down(&daemon).await;
    0
}

/// Stop every runtime, then the servers they shared, while the clients
/// waiting for the stop hear that the server is alive; then tell them it
/// stopped.
pub(super) async fn shut_down(daemon: &Daemon) {
    daemon
        .telling_waiters(async {
            let runtimes = daemon.runtimes.borrow_mut().drain();
            for managed in runtimes {
                managed.drain_and_close().await;
            }
            let mut draining = std::mem::take(&mut *daemon.draining.borrow_mut());
            while draining.join_next().await.is_some() {}
            daemon.lsp_pool.clear_all().await;
        })
        .await;
    daemon
        .tell_waiters(&serde_json::json!({ "stopped": true }))
        .await;
    drop(std::mem::take(&mut *daemon.stopped.borrow_mut()));
}

/// Accept connections until nothing has been asked for `idle`, a
/// `{"stop": true}` request arrives, the process gets SIGTERM or SIGHUP, or
/// the socket file this server bound is gone or replaced (no client can
/// reach it again; checked on the idle check's schedule). Only a connection that
/// sends a request counts as asking: a probe that closes without one (a
/// starting server looking for stale sockets), or one that stays open and
/// silent, neither renews the server nor keeps it running. Then `leave`
/// runs (the socket goes, so the next call starts another server), the
/// connections that asked nothing close, and the calls taken finish; a
/// call's client that stops taking bytes is gone after the frames' silence
/// ([`super::frames`]).
#[cfg(test)]
pub(super) async fn serve_on(
    listener: tokio::net::UnixListener,
    daemon: &std::rc::Rc<Daemon>,
    idle: std::time::Duration,
    leave: impl FnOnce(),
) {
    serve_on_since(listener, daemon, idle, std::time::Instant::now(), leave).await;
}

async fn serve_on_with_signals(
    listener: tokio::net::UnixListener,
    daemon: &std::rc::Rc<Daemon>,
    idle: std::time::Duration,
    signals: Signals,
    leave: impl FnOnce(),
) {
    serve_on_since_with_signals(
        listener,
        daemon,
        idle,
        std::time::Instant::now(),
        signals,
        leave,
    )
    .await;
}

/// The idle clock's origin also anchors its checks, so tests can exercise an
/// expired check with a request already queued, without racing a wall timer.
#[cfg(test)]
pub(super) async fn serve_on_since(
    listener: tokio::net::UnixListener,
    daemon: &std::rc::Rc<Daemon>,
    idle: std::time::Duration,
    started: std::time::Instant,
    leave: impl FnOnce(),
) {
    serve_on_since_with_signals(listener, daemon, idle, started, Signals::register(), leave).await;
}

async fn serve_on_since_with_signals(
    listener: tokio::net::UnixListener,
    daemon: &std::rc::Rc<Daemon>,
    idle: std::time::Duration,
    started: std::time::Instant,
    signals: Signals,
    leave: impl FnOnce(),
) {
    use std::rc::Rc;
    use std::sync::Arc;
    // `(connected_streams, in_flight_calls, last_asked)`
    let state = Rc::new(std::cell::Cell::new((0usize, 0usize, started)));
    let max_accepted = MAX_CONNECTIONS + MAX_QUEUED_CONNECTIONS;
    let conn_slots = Arc::new(tokio::sync::Semaphore::new(max_accepted));
    let header_window = idle.min(HEADER_READ_BOUND);
    let current_uid = super::sockets::current_uid();
    let poll = idle.min(SOCKET_REFRESH);
    // The socket file as bound: a server whose file is unlinked or replaced
    // is unreachable, and would otherwise hold its language servers until
    // its idle expiry, renewed by calls already taken.
    let bound = socket_identity(&daemon.socket);
    // A fixed schedule: connections arriving between checks do not move it.
    let mut check = tokio::time::interval_at(tokio::time::Instant::from_std(started) + poll, poll);
    let mut next_id = 0u64;
    let Signals {
        mut terminate,
        mut hangup,
    } = signals;
    loop {
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            () = daemon.stop.notified() => break,
            () = signalled(&mut terminate) => break,
            () = signalled(&mut hangup) => break,
            _ = check.tick() => {
                if bound.is_some() && socket_identity(&daemon.socket) != bound {
                    break;
                }
                let (connected, calls, last) = state.get();
                if connected != 0 || calls != 0 || last.elapsed() < idle {
                    continue;
                }
                // A connection that was already queued when the check came
                // due is a call: taking it here, not dropping it with the
                // listener, keeps it from reading "closed without a reply"
                // and running in process.
                match std::future::poll_fn(|cx| std::task::Poll::Ready(listener.poll_accept(cx))).await {
                    std::task::Poll::Ready(accepted) => accepted,
                    std::task::Poll::Pending => break,
                }
            }
        };
        let Ok((stream, _)) = accepted else {
            tokio::time::sleep(ACCEPT_BACKOFF).await;
            continue;
        };
        // Enforce same-UID peer credentials. On macOS XNU, a fire-and-forget
        // `{"stop":true}` writer that already closed its fd before `accept()`
        // returns `EINVAL` from `getsockopt(LOCAL_PEERCRED)`; such half-closed
        // connections may ONLY deliver `{"stop":true}` (never tool calls).
        let peer_verified = match stream.peer_cred() {
            Ok(cred) if cred.uid() == current_uid => true,
            Ok(_) => continue,
            Err(_) => false,
        };
        // Bounded queued + active connection capacity; `stop` frames bypass `exec_slots`.
        let Ok(permit) = Arc::clone(&conn_slots).try_acquire_owned() else {
            continue;
        };
        let (connected, calls, last) = state.get();
        state.set((connected + 1, calls, last));
        next_id += 1;
        let id = format!("serve-{next_id}");
        let (daemon, state) = (Rc::clone(daemon), Rc::clone(&state));
        tokio::task::spawn_local(async move {
            let _permit = permit;
            let call = std::cell::Cell::new(None);
            let outcome = request::handle_with_window(
                &daemon,
                stream,
                id,
                header_window,
                peer_verified,
                || {
                    let (connected, calls, last) = state.get();
                    state.set((connected, calls + 1, last));
                    call.set(Some(octocode_engine::memory::CALLS.start()));
                },
            )
            .await;
            match outcome {
                request::Outcome::Asked => {
                    let (connected, calls, _) = state.get();
                    state.set((
                        connected.saturating_sub(1),
                        calls.saturating_sub(1),
                        std::time::Instant::now(),
                    ));
                    // The last running call ended and the calls grew the
                    // process: what they freed goes back to the system now,
                    // not at idle exit. A small call releases nothing.
                    if call
                        .take()
                        .is_some_and(octocode_engine::memory::Call::ended)
                    {
                        drop(tokio::task::spawn_blocking(
                            octocode_engine::memory::release_freed_memory,
                        ));
                    }
                }
                request::Outcome::Stop | request::Outcome::Silent => {
                    let (connected, calls, last) = state.get();
                    state.set((connected.saturating_sub(1), calls, last));
                }
            }
        });
    }
    // A connection not yet accepted is refused, so its client retries or runs
    // in process; one that asked nothing closes; the calls taken finish first.
    drop(listener);
    leave();
    daemon.leaving.send_replace(true);
    daemon.tell_draining(state.get().1).await;
    let all = octocode_engine::num::saturating_u32(max_accepted);
    let _ = daemon.telling_waiters(conn_slots.acquire_many(all)).await;
}

struct Signals {
    terminate: Option<tokio::signal::unix::Signal>,
    hangup: Option<tokio::signal::unix::Signal>,
}

impl Signals {
    fn register() -> Self {
        Self {
            terminate: listen(tokio::signal::unix::SignalKind::terminate()),
            hangup: listen(tokio::signal::unix::SignalKind::hangup()),
        }
    }
}

/// A listener for `kind`, or `None` when the process cannot register one.
fn listen(kind: tokio::signal::unix::SignalKind) -> Option<tokio::signal::unix::Signal> {
    tokio::signal::unix::signal(kind).ok()
}

/// Resolves when `signal` arrives, and never without one: a stop signal
/// leaves through the same path as idle or a stop request, so the socket
/// goes and the language servers stop gracefully.
async fn signalled(signal: &mut Option<tokio::signal::unix::Signal>) {
    match signal {
        Some(signal) => {
            signal.recv().await;
        }
        None => std::future::pending().await,
    }
}

/// Make the socket reachable by its owner only.
pub(super) fn restrict(socket: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))
}

/// A bound server listener, its `(device, inode)` identity, and its lifetime
/// `<socket>.lock` exclusive `flock` guard.
pub(super) struct ClaimedSocket {
    pub(super) listener: std::os::unix::net::UnixListener,
    pub(super) identity: Option<(u64, u64)>,
    pub(super) lock: super::sockets::SocketLock,
}

/// Bind the socket for this server: the listener, the bound file's identity
/// ([`socket_identity`]), and the open `<socket>.lock` guard held for the
/// server's lifetime, restricted to its owner. Otherwise the outcome to
/// announce instead: [`Startup::Existing`] when a server answers on it or holds
/// `<socket>.lock`, or why none can. A stale socket nobody answers on is
/// replaced only after verifying it is a Unix domain socket.
pub(super) fn claim(socket: &Path) -> Result<ClaimedSocket, Startup> {
    use std::os::unix::net::{UnixListener, UnixStream};
    let failed = |what: &str, error: std::io::Error| {
        Startup::Unavailable(format!("cannot {what} {}: {error}", socket.display()))
    };
    let dir = socket.parent().ok_or_else(|| {
        Startup::Unavailable(format!(
            "cannot bind {}: has no directory",
            socket.display()
        ))
    })?;
    let uid = super::sockets::current_uid();
    if super::sockets::private_dir(dir, uid).is_none() {
        return Err(Startup::Unavailable(format!(
            "cannot bind {}: {} is not a private directory of this user",
            socket.display(),
            dir.display()
        )));
    }
    let _dir_locked = lock(dir).map_err(|error| failed("lock the directory of", error))?;
    let socket_lock = match super::sockets::SocketLock::try_acquire(socket) {
        Ok(Some(guard)) => guard,
        Ok(None) => return Err(Startup::Existing),
        Err(error) => {
            if super::sockets::is_unix_socket(socket) && UnixStream::connect(socket).is_ok() {
                return Err(Startup::Existing);
            }
            return Err(failed("bind", error));
        }
    };
    let listener = match UnixListener::bind(socket) {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            if UnixStream::connect(socket).is_ok() {
                socket_lock.cleanup();
                return Err(Startup::Existing);
            }
            if !super::sockets::is_unix_socket(socket) {
                socket_lock.cleanup();
                return Err(Startup::Unavailable(format!(
                    "cannot bind {}: existing path is not a socket",
                    socket.display()
                )));
            }
            if let Err(remove_err) = std::fs::remove_file(socket) {
                socket_lock.cleanup();
                return Err(failed("replace the stale", remove_err));
            }
            match UnixListener::bind(socket) {
                Ok(listener) => listener,
                Err(bind_err) => {
                    socket_lock.cleanup();
                    return Err(failed("bind", bind_err));
                }
            }
        }
        Err(error) => {
            socket_lock.cleanup();
            return Err(failed("bind", error));
        }
    };
    let ours = socket_identity(socket);
    // A socket whose mode is left to the umask is not served.
    if let Err(error) = restrict(socket) {
        remove_if_ours(socket, ours);
        socket_lock.cleanup();
        return Err(failed("restrict", error));
    }
    Ok(ClaimedSocket {
        listener,
        identity: ours,
        lock: socket_lock,
    })
}

/// An exclusive lock on `dir`, held until the returned handle drops.
fn lock(dir: &Path) -> std::io::Result<std::fs::File> {
    use std::os::fd::AsRawFd as _;
    let dir = std::fs::File::open(dir)?;
    loop {
        // SAFETY: `dir` is an open descriptor for the whole call.
        if unsafe { libc::flock(dir.as_raw_fd(), libc::LOCK_EX) } == 0 {
            return Ok(dir);
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}
