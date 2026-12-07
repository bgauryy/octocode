//! Single-window CLI handoff (`tinyeditor -r <path>` / `--reuse-window`): switches the most
//! recently active `tinyeditor` window in place over a private mode-`0700` control socket.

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

/// Starts listening for `tinyeditor -r <path>` requests on `<home>/run/window-<pid>.ctl`.
pub(crate) fn start_listener(home: &Path, tx: Sender<Msg>, ctx: Context) -> HandoffListener {
    #[cfg(unix)]
    {
        if let Some(path) = bind_unix_listener(home, tx, ctx) {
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
fn bind_unix_listener(home: &Path, tx: Sender<Msg>, ctx: Context) -> Option<PathBuf> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::FileTypeExt;
    use std::os::unix::net::UnixListener;

    let run_dir = tiny_agent::socket::create_run_dir(home).ok()?;
    let sock_path = run_dir.join(format!("window-{}.ctl", std::process::id()));
    if sock_path.as_os_str().as_encoded_bytes().len() > tiny_agent::socket::MAX_SOCKET_PATH {
        return None;
    }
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

/// Sends an `OPEN` handoff to the newest live `tinyeditor` window in `home`.
/// Returns `true` when an existing window accepted and switched to `target`.
pub fn try_handoff_to_existing_window(home: &Path, target: Option<&Path>, trust: bool) -> bool {
    #[cfg(unix)]
    {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixStream;
        use std::time::{Duration, SystemTime};

        let run_dir = tiny_agent::socket::run_dir(home);
        let Ok(entries) = std::fs::read_dir(&run_dir) else {
            return false;
        };
        let mut candidates: Vec<(SystemTime, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if !name.starts_with("window-")
                    || !Path::new(&name)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("ctl"))
                {
                    return None;
                }
                let modified = e
                    .metadata()
                    .ok()?
                    .modified()
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                Some((modified, e.path()))
            })
            .collect();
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
    #[cfg(not(unix))]
    {
        let _ = (home, target, trust);
        false
    }
}
