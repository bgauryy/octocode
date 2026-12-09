//! Single-window CLI handoff (`tinyeditor -r <path>` / `--reuse-window`): switches the most
//! recently active `tinyeditor` window in place over [`tiny_core::agent::LocalListener`] (private
//! mode-`0600` Unix socket on macOS/Linux; authenticated `127.0.0.1` loopback token file on
//! Windows). Falls back to `/tmp/tinyeditor-<uid>/<home_hash>-<pid>.ctl` on Unix when `<home>/run`
//! exceeds `sockaddr_un.sun_path` (`103` bytes on macOS).

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, SystemTime};

use eframe::egui::{Context, ViewportCommand};
use tiny_core::agent::{LocalListener, LocalStream};

use crate::app::msg::Msg;

/// Guard that stops the accept loop and unlinks the window's control endpoint on exit.
pub(crate) struct HandoffListener {
    socket_path: Option<PathBuf>,
    stop: Arc<AtomicBool>,
}

impl Drop for HandoffListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(path) = self.socket_path.take() {
            let _ = LocalStream::connect(&path);
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Starts listening for `tinyeditor -r <path>` requests on `<home>/run/window-<pid>.ctl` (or the
/// private `/tmp/tinyeditor-<uid>` fallback when a Unix `home` path is too long).
pub(crate) fn start_listener(home: &Path, tx: Sender<Msg>, ctx: Context) -> HandoffListener {
    let stop = Arc::new(AtomicBool::new(false));
    let fallback = Path::new(tiny_core::agent::socket::FALLBACK_BASE);
    if let Some(path) = bind_local_listener_in(
        home,
        fallback,
        std::process::id(),
        tx,
        ctx,
        Arc::clone(&stop),
        false,
    ) {
        return HandoffListener {
            socket_path: Some(path),
            stop,
        };
    }
    HandoffListener {
        socket_path: None,
        stop,
    }
}

fn choose_handoff_socket_path(home: &Path, fallback_base: &Path, pid: u32) -> Option<PathBuf> {
    let run_dir = tiny_core::agent::socket::create_run_dir(home).ok()?;
    let direct = run_dir.join(format!("window-{pid}.ctl"));
    #[cfg(not(unix))]
    {
        let _ = fallback_base;
        return Some(direct);
    }
    #[cfg(unix)]
    {
        if direct.as_os_str().as_encoded_bytes().len() <= tiny_core::agent::socket::MAX_SOCKET_PATH
        {
            return Some(direct);
        }
        let uid = tiny_core::agent::socket::owner(&std::fs::metadata(&run_dir).ok()?);
        let canon_home = home.canonicalize().ok()?;
        let home_hash = tiny_core::agent::socket::root_hash(&canon_home);
        let dir = tiny_core::agent::socket::fallback_dir(fallback_base, uid);
        tiny_core::agent::socket::create_private_dir(&dir, uid).ok()?;
        let fallback = dir.join(format!("{home_hash}-{pid}.ctl"));
        (fallback.as_os_str().as_encoded_bytes().len() <= tiny_core::agent::socket::MAX_SOCKET_PATH)
            .then_some(fallback)
    }
}

fn bind_local_listener_in(
    home: &Path,
    fallback_base: &Path,
    pid: u32,
    tx: Sender<Msg>,
    ctx: Context,
    stop: Arc<AtomicBool>,
    force_loopback: bool,
) -> Option<PathBuf> {
    let sock_path = choose_handoff_socket_path(home, fallback_base, pid)?;
    if std::fs::symlink_metadata(&sock_path).is_ok() {
        let _ = std::fs::remove_file(&sock_path);
    }
    let listener = if force_loopback {
        LocalListener::bind_loopback_token(&sock_path).ok()?
    } else {
        LocalListener::bind(&sock_path).ok()?
    };
    let _ = std::thread::Builder::new()
        .name("window-handoff".into())
        .spawn(move || {
            loop {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let Ok(mut stream) = listener.accept() else {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                    continue;
                };
                if stop.load(Ordering::Acquire) {
                    break;
                }
                handle_handoff_stream(&mut stream, &tx, &ctx);
            }
        });
    Some(sock_path)
}

fn handle_handoff_stream(stream: &mut LocalStream, tx: &Sender<Msg>, ctx: &Context) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let Ok(read_half) = stream.try_clone() else {
        return;
    };
    let mut line = String::new();
    let mut reader = BufReader::new(read_half);
    if reader.read_line(&mut line).is_err() || line.len() > 8192 {
        return;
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
        let _ = stream.flush();
    }
}

fn collect_ctl_candidates(dir: &Path, prefix: &str, out: &mut Vec<(SystemTime, PathBuf)>) {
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
    try_handoff_in(
        home,
        Path::new(tiny_core::agent::socket::FALLBACK_BASE),
        target,
        trust,
    )
}

fn try_handoff_in(home: &Path, fallback_base: &Path, target: Option<&Path>, trust: bool) -> bool {
    let run_dir = tiny_core::agent::socket::run_dir(home);
    let mut candidates = Vec::new();
    collect_ctl_candidates(&run_dir, "window-", &mut candidates);
    #[cfg(unix)]
    if let (Ok(meta), Ok(canon_home)) = (std::fs::symlink_metadata(&run_dir), home.canonicalize())
        && meta.is_dir()
    {
        let uid = tiny_core::agent::socket::owner(&meta);
        let dir = tiny_core::agent::socket::fallback_dir(fallback_base, uid);
        if tiny_core::agent::socket::check_private_dir(&dir, uid).is_ok() {
            let prefix = format!("{}-", tiny_core::agent::socket::root_hash(&canon_home));
            collect_ctl_candidates(&dir, &prefix, &mut candidates);
        }
    }
    #[cfg(not(unix))]
    let _ = fallback_base;

    candidates.sort_by_key(|b| std::cmp::Reverse(b.0));
    let payload_path = target
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let trust_str = if trust { "1" } else { "0" };
    for (_ts, sock_path) in candidates {
        let Ok(mut stream) = LocalStream::connect(&sock_path) else {
            continue;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
        let msg = format!("OPEN\t{trust_str}\t{payload_path}\n");
        if stream.write_all(msg.as_bytes()).is_err() || stream.flush().is_err() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn long_home_falls_back_to_short_private_socket_and_completes_handoff() {
        let base = tempfile::TempDir::new().unwrap();
        let fallback_base = tempfile::TempDir::new().unwrap();
        let long_home = base.path().join(
            "deeply/nested/profile/directory/that/pushes/socket/path/past/hundred/and/four/bytes",
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = Context::default();
        let stop = Arc::new(AtomicBool::new(false));
        let sock = bind_local_listener_in(
            &long_home,
            fallback_base.path(),
            999_991,
            tx,
            ctx,
            Arc::clone(&stop),
            false,
        )
        .expect("bind fallback socket for long home");
        let guard = HandoffListener {
            socket_path: Some(sock.clone()),
            stop,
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
        match rx.recv_timeout(Duration::from_secs(1)).unwrap() {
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

    #[test]
    fn loopback_token_handoff_switches_window_and_rejects_unauthenticated_peer() {
        let base = tempfile::TempDir::new().unwrap();
        let fallback_base = tempfile::TempDir::new().unwrap();
        let home = base.path().join("home");
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = Context::default();
        let stop = Arc::new(AtomicBool::new(false));
        let sock = bind_local_listener_in(
            &home,
            fallback_base.path(),
            888_123,
            tx,
            ctx,
            Arc::clone(&stop),
            true,
        )
        .expect("bind loopback token handoff endpoint");
        let guard = HandoffListener {
            socket_path: Some(sock.clone()),
            stop,
        };
        let descriptor = std::fs::read_to_string(&sock).unwrap();
        let port: u16 = descriptor
            .lines()
            .find_map(|l| l.strip_prefix("port="))
            .unwrap()
            .parse()
            .unwrap();
        if let Ok(mut rogue) = std::net::TcpStream::connect(("127.0.0.1", port)) {
            let _ = rogue.write_all(b"AUTH 0000\nOPEN\t1\t/rogue\n");
        }
        assert!(rx.recv_timeout(Duration::from_millis(80)).is_err());

        let target = base.path().join("win-folder");
        assert!(try_handoff_in(
            &home,
            fallback_base.path(),
            Some(&target),
            false
        ));
        match rx.recv_timeout(Duration::from_secs(1)).unwrap() {
            Msg::HandoffOpen {
                target: got,
                trust: got_trust,
            } => {
                assert_eq!(got, Some(target));
                assert!(!got_trust);
            }
            _ => panic!("expected Msg::HandoffOpen"),
        }
        drop(guard);
    }
}
