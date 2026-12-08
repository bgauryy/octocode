//! Single-window CLI handoff (`tinyeditor -r <path>` / `--reuse-window`): switches the most
//! recently active `tinyeditor` window in place over a private mode-`0700` control socket.
//! Falls back to `/tmp/tinyeditor-<uid>/window-<home_hash>-<pid>.ctl` when `<home>/run` exceeds
//! `sockaddr_un.sun_path` (`103` bytes on macOS).

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use eframe::egui::{Context, ViewportCommand};

use crate::app::msg::Msg;

/// Guard that unlinks the window's control socket when the window exits.
pub(crate) struct HandoffListener {
    socket_path: Option<PathBuf>,
}

impl Drop for HandoffListener {
    fn drop(&mut self) {
        if let Some(path) = self.socket_path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Starts listening for `tinyeditor -r <path>` requests on `<home>/run/window-<pid>.ctl` (or the
/// private `/tmp/tinyeditor-<uid>` fallback when `home` is long).
pub(crate) fn start_listener(home: &Path, tx: Sender<Msg>, ctx: Context) -> HandoffListener {
    #[cfg(unix)]
    {
        let fallback = Path::new(tiny_agent::socket::FALLBACK_BASE);
        if let Some(path) = bind_unix_listener_in(home, fallback, std::process::id(), tx, ctx) {
            return HandoffListener {
                socket_path: Some(path),
            };
        }
    }
    #[cfg(not(unix))]
    let _ = (home, tx, ctx);
    HandoffListener { socket_path: None }
}

#[cfg(unix)]
fn choose_handoff_socket_path(home: &Path, fallback_base: &Path, pid: u32) -> Option<PathBuf> {
    let run_dir = tiny_agent::socket::create_run_dir(home).ok()?;
    let direct = run_dir.join(format!("window-{pid}.ctl"));
    if direct.as_os_str().as_encoded_bytes().len() <= tiny_agent::socket::MAX_SOCKET_PATH {
        return Some(direct);
    }
    let uid = tiny_agent::socket::owner(&std::fs::metadata(&run_dir).ok()?);
    let canon_home = home.canonicalize().ok()?;
    let home_hash = tiny_agent::socket::root_hash(&canon_home);
    let dir = tiny_agent::socket::fallback_dir(fallback_base, uid);
    tiny_agent::socket::create_private_dir(&dir, uid).ok()?;
    let fallback = dir.join(format!("{home_hash}-{pid}.ctl"));
    (fallback.as_os_str().as_encoded_bytes().len() <= tiny_agent::socket::MAX_SOCKET_PATH)
        .then_some(fallback)
}

#[cfg(unix)]
fn bind_unix_listener_in(
    home: &Path,
    fallback_base: &Path,
    pid: u32,
    tx: Sender<Msg>,
    ctx: Context,
) -> Option<PathBuf> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::FileTypeExt;
    use std::os::unix::net::UnixListener;

    let sock_path = choose_handoff_socket_path(home, fallback_base, pid)?;
    if let Ok(meta) = std::fs::symlink_metadata(&sock_path)
        && meta.file_type().is_socket()
    {
        let _ = std::fs::remove_file(&sock_path);
    }
    let listener = UnixListener::bind(&sock_path).ok()?;
    let _ = std::thread::Builder::new()
        .name("window-handoff".into())
        .spawn(move || {
            for incoming in listener.incoming() {
                let Ok(mut stream) = incoming else { continue };
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(500)));
                let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(500)));
                let mut line = String::new();
                {
                    let mut reader = BufReader::new(&stream);
                    if reader.read_line(&mut line).is_err() || line.len() > 8192 {
                        continue;
                    }
                }
                let trimmed = line.trim_end_matches(['\r', '\n']);
                if let Some(rest) = trimmed.strip_prefix("OPEN\t")
                    && let Some((trust_flag, raw_path)) = rest.split_once('\t')
                {
                    let trust = trust_flag == "1";
                    let target = if raw_path.is_empty() {
                        None
                    } else {
                        Some(PathBuf::from(raw_path))
                    };
                    let _ = tx.send(Msg::HandoffOpen { target, trust });
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    ctx.request_repaint();
                    let _ = stream.write_all(b"OK\n");
                }
            }
        });
    Some(sock_path)
}

#[cfg(unix)]
fn collect_ctl_candidates(
    dir: &Path,
    prefix: &str,
    out: &mut Vec<(std::time::SystemTime, PathBuf)>,
) {
    use std::time::SystemTime;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with(prefix)
            || !Path::new(&name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ctl"))
        {
            continue;
        }
        let Some(rest) = name
            .strip_prefix(prefix)
            .and_then(|s| s.strip_suffix(".ctl"))
        else {
            continue;
        };
        if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        out.push((modified, e.path()));
    }
}

/// Sends an `OPEN` handoff to the newest live `tinyeditor` window in `home`.
/// Returns `true` when an existing window accepted and switched to `target`.
pub fn try_handoff_to_existing_window(home: &Path, target: Option<&Path>, trust: bool) -> bool {
    #[cfg(unix)]
    {
        try_handoff_in(
            home,
            Path::new(tiny_agent::socket::FALLBACK_BASE),
            target,
            trust,
        )
    }
    #[cfg(not(unix))]
    {
        let _ = (home, target, trust);
        false
    }
}

#[cfg(unix)]
fn try_handoff_in(home: &Path, fallback_base: &Path, target: Option<&Path>, trust: bool) -> bool {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let run_dir = tiny_agent::socket::run_dir(home);
    let mut candidates = Vec::new();
    collect_ctl_candidates(&run_dir, "window-", &mut candidates);
    if let (Ok(meta), Ok(canon_home)) = (std::fs::symlink_metadata(&run_dir), home.canonicalize())
        && meta.is_dir()
    {
        let uid = tiny_agent::socket::owner(&meta);
        let dir = tiny_agent::socket::fallback_dir(fallback_base, uid);
        if tiny_agent::socket::check_private_dir(&dir, uid).is_ok() {
            let prefix = format!("{}-", tiny_agent::socket::root_hash(&canon_home));
            collect_ctl_candidates(&dir, &prefix, &mut candidates);
        }
    }
    candidates.sort_by_key(|b| std::cmp::Reverse(b.0));
    let payload_path = target
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let trust_str = if trust { "1" } else { "0" };
    for (_ts, sock_path) in candidates {
        let Ok(mut stream) = UnixStream::connect(&sock_path) else {
            continue;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
        let msg = format!("OPEN\t{trust_str}\t{payload_path}\n");
        if stream.write_all(msg.as_bytes()).is_err() {
            continue;
        }
        let mut reply = String::new();
        let mut reader = BufReader::new(stream);
        if reader.read_line(&mut reply).is_ok() && reply.trim() == "OK" {
            return true;
        }
    }
    false
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn long_home_falls_back_to_short_private_socket_and_completes_handoff() {
        let base = tempfile::TempDir::new().unwrap();
        let fallback_base = tempfile::TempDir::new().unwrap();
        let long_home = base.path().join(
            "deeply/nested/profile/directory/that/pushes/socket/path/past/hundred/and/four/bytes",
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = Context::default();
        let sock = bind_unix_listener_in(&long_home, fallback_base.path(), 999_991, tx, ctx)
            .expect("bind fallback socket for long home");
        let guard = HandoffListener {
            socket_path: Some(sock.clone()),
        };
        assert!(
            sock.starts_with(fallback_base.path()),
            "expected fallback socket under {}, got {}",
            fallback_base.path().display(),
            sock.display()
        );
        let target = base.path().join("workspace-b");
        assert!(try_handoff_in(
            &long_home,
            fallback_base.path(),
            Some(&target),
            true
        ));
        match rx.recv_timeout(std::time::Duration::from_secs(1)).unwrap() {
            Msg::HandoffOpen {
                target: got,
                trust: got_trust,
            } => {
                assert_eq!(got, Some(target));
                assert!(got_trust);
            }
            _ => panic!("expected Msg::HandoffOpen"),
        }
        drop(guard);
    }
}
