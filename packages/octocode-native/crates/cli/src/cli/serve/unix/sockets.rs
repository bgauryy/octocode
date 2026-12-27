//! The per-user socket directory: socket paths, the live servers in it,
//! stopping them, and removing the sockets nobody answers on.
//!
//! There is no cap on live servers. A server's life is its own idle expiry
//! (`daemon::IDLE_EXIT`), which only requests renew, and the language
//! servers it holds are bounded by their pool (idle timeout and memory
//! budget). A count quota stopped a warm server, and with it the language
//! servers another agent had loaded, only to make room for a new one.

use std::path::{Path, PathBuf};

/// The request line that asks a server to stop.
#[cfg(test)]
pub(super) const STOP: &[u8] = b"{\"stop\":true}\n";

/// Current effective user id (`getuid`).
pub(super) fn current_uid() -> u32 {
    // SAFETY: getuid has no preconditions.
    unsafe { libc::getuid() }
}

/// This user's socket directory under `temp`, and the user.
pub(super) fn socket_dir(temp: &Path) -> (PathBuf, u32) {
    let uid = current_uid();
    (temp.join(format!("octocode-{uid}")), uid)
}

/// The socket file's identity, `(device, inode)`, taken right after bind.
pub(super) fn socket_identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(path)
        .ok()
        .map(|meta| (meta.dev(), meta.ino()))
}

/// Remove `path` only while it is still the socket this server bound: a
/// successor that rebound the path keeps its live socket.
pub(super) fn remove_if_ours(path: &Path, ours: Option<(u64, u64)>) {
    if ours.is_some() && socket_identity(path) == ours {
        let _ = std::fs::remove_file(path);
    }
}

/// Companion lockfile path (`<socket>.lock`) held with `flock(LOCK_EX)` for the
/// entire lifetime of a running warm daemon.
pub(super) fn lock_path(socket: &Path) -> PathBuf {
    let mut path = socket.as_os_str().to_os_string();
    path.push(".lock");
    PathBuf::from(path)
}

/// Whether `path` is an existing Unix domain socket (never following symlinks).
pub(super) fn is_unix_socket(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt as _;
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_socket())
}

/// Lifetime exclusive `flock` guard on `<socket>.lock` (`0o600`, `O_NOFOLLOW`).
pub(super) struct SocketLock {
    file: std::fs::File,
    path: PathBuf,
    identity: Option<(u64, u64)>,
}

impl SocketLock {
    /// Try to acquire `<socket>.lock` non-blockingly (`LOCK_EX | LOCK_NB`).
    /// Returns `Ok(None)` when another live daemon holds the lock.
    pub(super) fn try_acquire(socket: &Path) -> std::io::Result<Option<Self>> {
        use std::os::fd::AsRawFd as _;
        use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
        let path = lock_path(socket);
        for _ in 0..4 {
            let file = std::fs::OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
                .open(&path)?;
            // SAFETY: `file` is a valid open descriptor for the duration of `flock`.
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.raw_os_error() == Some(libc::EAGAIN)
                {
                    return Ok(None);
                }
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
            let open_meta = file.metadata()?;
            let open_id = (open_meta.dev(), open_meta.ino());
            let disk_id = std::fs::symlink_metadata(&path)
                .ok()
                .map(|meta| (meta.dev(), meta.ino()));
            if disk_id != Some(open_id) {
                // Previous daemon unlinked `<socket>.lock` right as we opened it; retry.
                continue;
            }
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
            return Ok(Some(Self {
                file,
                path,
                identity: Some(open_id),
            }));
        }
        Err(std::io::Error::other("contended socket lockfile"))
    }

    /// Unlink `<socket>.lock` while still holding `flock` if its inode is ours.
    pub(super) fn cleanup(&self) {
        use std::os::unix::fs::MetadataExt as _;
        let _keep_open = &self.file;
        let current = std::fs::symlink_metadata(&self.path)
            .ok()
            .map(|meta| (meta.dev(), meta.ino()));
        if self.identity.is_some() && current == self.identity {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Whether `<socket>.lock` is currently held by a live daemon via `flock`.
pub(super) fn is_socket_locked(socket: &Path) -> bool {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let path = lock_path(socket);
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&path)
    else {
        return false;
    };
    // SAFETY: `file` is a valid open descriptor; unlocked immediately if acquired.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        // SAFETY: `file` is open and held by us; release before closing.
        unsafe {
            libc::flock(file.as_raw_fd(), libc::LOCK_UN);
        }
        false
    } else {
        let err = std::io::Error::last_os_error();
        err.kind() == std::io::ErrorKind::WouldBlock || err.raw_os_error() == Some(libc::EAGAIN)
    }
}

fn socket_path_too_long(temp: &Path, key: &str) -> bool {
    let (dir, _) = socket_dir(temp);
    let socket = dir.join(format!("serve-{key}.sock"));
    std::os::unix::net::SocketAddr::from_pathname(&socket).is_err()
}

/// Resolve the socket path for `key` under `primary` (`std::env::temp_dir()`),
/// falling back to `/tmp/octocode-<uid>` (verified with [`private_dir`]) when
/// `primary` exceeds `SUN_LEN`.
pub(super) fn socket_for(key: &str) -> Result<PathBuf, String> {
    socket_for_with_primary(&std::env::temp_dir(), key)
}

pub(super) fn socket_for_with_primary(primary: &Path, key: &str) -> Result<PathBuf, String> {
    if socket_path_too_long(primary, key) {
        let fallback = Path::new("/tmp");
        if fallback != primary {
            return socket_in(fallback, key);
        }
    }
    socket_in(primary, key)
}

/// Candidate temp roots (`std::env::temp_dir()` and `/tmp`), deduplicated.
pub(super) fn candidate_temp_roots() -> Vec<PathBuf> {
    let primary = std::env::temp_dir();
    let fallback = Path::new("/tmp").to_path_buf();
    let same = primary == fallback
        || match (
            std::fs::canonicalize(&primary),
            std::fs::canonicalize(&fallback),
        ) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
    if same {
        vec![primary]
    } else {
        vec![primary, fallback]
    }
}

/// The socket for `key` in this user's private directory under `temp`, or
/// why it cannot be used. The length limit is the platform's own
/// (`sockaddr_un`, 104 bytes on macOS, 108 on Linux).
pub(super) fn socket_in(temp: &Path, key: &str) -> Result<PathBuf, String> {
    let (dir, uid) = socket_dir(temp);
    let socket = dir.join(format!("serve-{key}.sock"));
    if std::os::unix::net::SocketAddr::from_pathname(&socket).is_err() {
        return Err(format!("socket path too long: {}", socket.display()));
    }
    private_dir(&dir, uid)
        .ok_or_else(|| format!("{} is not a private directory of this user", dir.display()))?;
    Ok(socket)
}

/// A directory only user `uid` can enter, created when missing.
pub(super) fn private_dir(dir: &Path, uid: u32) -> Option<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    if !dir.exists() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .ok()?;
    }
    let meta = std::fs::symlink_metadata(dir).ok()?;
    (meta.is_dir() && meta.uid() == uid && meta.permissions().mode() & 0o077 == 0).then_some(())
}

/// Ask every live server with a socket in `dir` to stop.
#[cfg(test)]
pub(super) fn stop_in(dir: &Path) {
    for (_, stream) in live_servers(dir, None) {
        ask_to_stop(stream);
    }
}

/// The server sockets in `dir` other than `own`, each with a connection to
/// the server answering on it. A socket nobody answers on AND whose companion
/// `<socket>.lock` is not held (its server was killed before its idle exit) is
/// removed; a socket whose `.lock` is held stays untouched even under `EMFILE`
/// or listen-backlog saturation.
pub(super) fn live_servers(
    dir: &Path,
    own: Option<&Path>,
) -> Vec<(PathBuf, std::os::unix::net::UnixStream)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut live = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let named_socket = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("serve-") && name.ends_with(".sock"));
        if !named_socket || own == Some(path.as_path()) || !is_unix_socket(&path) {
            continue;
        }
        match std::os::unix::net::UnixStream::connect(&path) {
            Ok(stream) => live.push((path, stream)),
            Err(_) => {
                if !is_socket_locked(&path) && is_unix_socket(&path) {
                    let _ = std::fs::remove_file(&path);
                    let lock = lock_path(&path);
                    if !is_socket_locked(&path)
                        && std::fs::symlink_metadata(&lock)
                            .is_ok_and(|meta| meta.file_type().is_file())
                    {
                        let _ = std::fs::remove_file(&lock);
                    }
                }
            }
        }
    }
    live
}

/// The server sockets in `dir`, this server's included: the server processes
/// that share the language-server memory budget. A socket whose server was
/// killed still counts until it is pruned, which only makes each part
/// smaller.
pub(super) fn server_socket_count(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with("serve-") && name.ends_with(".sock"))
            })
            .count()
    })
}

/// Ask the server on `stream` to stop.
#[cfg(test)]
pub(super) fn ask_to_stop(mut stream: std::os::unix::net::UnixStream) {
    use std::io::Write as _;
    let _ = stream.write_all(STOP);
}

/// When a server starts: remove the sibling sockets nobody answers on, and
/// the bind probes (`.probe-<pid>-<seq>.sock`, [`super::startup`]) of
/// processes that are gone: a probe removes its own file at once, so one
/// left behind outlived its process. A live sibling is only probed (the
/// connection closes without a request, which a server does not count as
/// being asked).
pub(super) fn remove_stale_sockets(own: &Path) {
    let Some(dir) = own.parent() else { return };
    drop(live_servers(dir, Some(own)));
    remove_orphan_probes(dir);
}

/// Remove the bind probes in `dir` whose process is gone.
fn remove_orphan_probes(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let pid = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix(".probe-"))
            .and_then(|rest| rest.strip_suffix(".sock"))
            .and_then(|rest| rest.split_once('-'))
            .and_then(|(pid, _)| pid.parse::<libc::pid_t>().ok());
        if let Some(pid) = pid
            && !process_alive(pid)
            && is_unix_socket(&path)
        {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Whether a process with id `pid` exists (one of another user's counts).
fn process_alive(pid: libc::pid_t) -> bool {
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 checks existence and permission and sends nothing.
    let rc = unsafe { libc::kill(pid, 0) };
    rc == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// Mark `socket` as just asked: its modification time says when the server
/// on it last read a request. It orders nothing here; it is the signal of
/// demand for whoever lists the socket directory.
pub(super) fn touch(socket: &Path) {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(socket.as_os_str().as_bytes()) else {
        return;
    };
    // SAFETY: `path` is NUL-terminated and outlives the call; null times
    // set both times to now.
    unsafe {
        libc::utimes(path.as_ptr(), std::ptr::null());
    }
}

/// Stop warm servers and require an acknowledgement after their work drains.
/// A failure leaves cache deletion to a later retry after the server stops.
pub(in crate::cli) async fn stop_all_and_wait() -> Result<(), String> {
    let roots = candidate_temp_roots();
    let silence = octocode_io::http::READ_STALL;
    tokio::task::spawn_blocking(move || {
        for temp in roots {
            stop_and_wait_in(&temp, silence)?;
        }
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// The in-flight count a draining server announces (`{"draining":N}`).
pub(super) fn draining(line: &str) -> Option<u64> {
    serde_json::from_str::<serde_json::Value>(line).ok()?["draining"].as_u64()
}

/// [`stop_all_and_wait`] for this user's socket directory under `temp`.
/// A draining server says it is alive at least each heartbeat
/// ([`super::frames`]), so the wait lasts as long as its calls do; one that
/// sends nothing for `silence` (stopped, hung) ends the wait with an error.
pub(super) fn stop_and_wait_in(temp: &Path, silence: std::time::Duration) -> Result<(), String> {
    use std::io::{BufRead, Read, Write};
    let (dir, uid) = socket_dir(temp);
    if !dir.exists() {
        return Ok(());
    }
    private_dir(&dir, uid).ok_or_else(|| "warm server directory is not private".to_owned())?;
    let servers = live_servers(&dir, None);
    for (_, mut stream) in servers {
        stream
            .set_read_timeout(Some(silence))
            .map_err(|error| error.to_string())?;
        stream
            .set_write_timeout(Some(silence))
            .map_err(|error| error.to_string())?;
        stream
            .write_all(b"{\"stop\":true,\"drain\":true}\n")
            .map_err(|error| error.to_string())?;
        let mut reader = std::io::BufReader::new(stream);
        let mut line = String::new();
        loop {
            line.clear();
            (&mut reader)
                .take(256)
                .read_line(&mut line)
                .map_err(|error| match error.kind() {
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => format!(
                        "A warm server sent nothing for {} s while it drained its calls; the cache was not cleared, and that server may still be running calls that use it. Rerun cache clear after it exits.",
                        silence.as_secs()
                    ),
                    _ => error.to_string(),
                })?;
            if let Some(in_flight) = draining(&line) {
                if in_flight > 0 {
                    eprintln!(
                        "Waiting for {in_flight} call(s) in flight on a warm server to finish before clearing the cache; Ctrl-C stops waiting."
                    );
                }
            } else if !alive(&line) {
                break;
            }
        }
        if line.trim() != "{\"stopped\":true}" {
            return Err("A warm server stopped without confirming that its calls drained; rerun cache clear after it exits.".into());
        }
    }
    Ok(())
}

/// Whether `line` is a heartbeat frame ([`super::frames::ALIVE`]).
fn alive(line: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(line)
        .ok()
        .is_some_and(|frame| frame.get(super::frames::ALIVE).is_some())
}
