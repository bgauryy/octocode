//! The window's side of the daemon: connect (or start it), spawn or attach a session, and
//! exchange input, resizes and output with it.

use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use super::wire::{
    DaemonSessionInfo, TAG_ATTACH, TAG_DETACH, TAG_ERROR, TAG_EXITED, TAG_FG_PROC, TAG_KILL,
    TAG_LIST, TAG_NOT_FOUND, TAG_PING, TAG_PONG, TAG_RAW_INPUT, TAG_RAW_OUTPUT, TAG_READY,
    TAG_RESIZE, TAG_SESSIONS, TAG_SPAWN, decode_ready, decode_sessions, put_str, read_frame,
    wire_len, write_frame,
};
use super::{SpawnSpec, socket_path};

pub struct AttachedDaemonPty {
    pub id: u64,
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only the tests read the shell's pid")
    )]
    pub shell_pid: u32,
    pub initial_fg_proc: Option<String>,
    pub initial_exited: Option<i32>,
    pub replay: Vec<u8>,
    pub writer: UnixStream,
    pub reader: UnixStream,
}

impl AttachedDaemonPty {
    pub fn write_input(&mut self, bytes: &[u8]) {
        let _ = write_frame(&mut self.writer, TAG_RAW_INPUT, bytes);
    }

    pub fn resize(&mut self, cols: u16, lines: u16, cell_w: u16, cell_h: u16) {
        let mut payload = [0u8; 8];
        payload[0..2].copy_from_slice(&cols.to_be_bytes());
        payload[2..4].copy_from_slice(&lines.to_be_bytes());
        payload[4..6].copy_from_slice(&cell_w.to_be_bytes());
        payload[6..8].copy_from_slice(&cell_h.to_be_bytes());
        let _ = write_frame(&mut self.writer, TAG_RESIZE, &payload);
    }

    pub fn detach(&mut self) {
        let _ = write_frame(&mut self.writer, TAG_DETACH, &[]);
    }
}

pub enum DaemonFrame {
    Output(Vec<u8>),
    ForegroundProc(Option<String>),
    Exited,
}

pub fn read_daemon_frame(reader: &mut UnixStream) -> std::io::Result<DaemonFrame> {
    loop {
        let (tag, payload) = read_frame(reader)?;
        match tag {
            TAG_RAW_OUTPUT => return Ok(DaemonFrame::Output(payload)),
            TAG_FG_PROC => {
                let s = std::str::from_utf8(&payload).unwrap_or("").trim();
                let fg = (!s.is_empty()).then(|| s.to_owned());
                return Ok(DaemonFrame::ForegroundProc(fg));
            }
            TAG_EXITED => return Ok(DaemonFrame::Exited),
            _ => {}
        }
    }
}

pub(super) fn ping_socket(sock: &Path) -> Result<()> {
    let mut stream = UnixStream::connect(sock)?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    write_frame(&mut stream, TAG_PING, &[])?;
    let (tag, _) = read_frame(&mut stream)?;
    if tag == TAG_PONG {
        Ok(())
    } else {
        bail!("unexpected ping reply")
    }
}

/// Connects immediately if a daemon socket is already up (`<0.2 ms`), without spawning.
pub fn try_connect(home: &Path) -> Option<UnixStream> {
    UnixStream::connect(socket_path(home)).ok()
}

/// Connects to the running daemon on `home`, spawning `tinyeditor --pty-daemon` when
/// running from the real `tinyeditor` binary and no daemon is up yet.
#[cold]
pub fn connect_or_spawn(home: &Path) -> Result<UnixStream> {
    let sock = socket_path(home);
    if let Ok(stream) = UnixStream::connect(&sock) {
        return Ok(stream);
    }
    let exe = std::env::current_exe()?;
    let is_tinyeditor = exe
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|name| name == "tinyeditor");
    if !is_tinyeditor {
        bail!(
            "not running from tinyeditor binary and no daemon socket at {}",
            sock.display()
        );
    }
    std::process::Command::new(&exe)
        .arg("--pty-daemon")
        .env("TINYEDITOR_HOME", home)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context("could not spawn tinyeditor --pty-daemon")?;

    for wait_ms in [1u64, 2, 4, 8, 16, 32, 64, 120] {
        std::thread::sleep(Duration::from_millis(wait_ms));
        if let Ok(stream) = UnixStream::connect(&sock) {
            return Ok(stream);
        }
    }
    UnixStream::connect(&sock).context("timed out waiting for pty-daemon socket")
}

/// The handle of a session the daemon answered `TAG_READY` for.
fn attached(stream: UnixStream, body: &[u8], what: &'static str) -> Result<AttachedDaemonPty> {
    let (id, shell_pid, fg_proc, exited, replay) = decode_ready(body).context(what)?;
    let reader = stream.try_clone()?;
    Ok(AttachedDaemonPty {
        id,
        shell_pid,
        initial_fg_proc: fg_proc,
        initial_exited: exited,
        replay,
        writer: stream,
        reader,
    })
}

#[cold]
pub fn spawn_via_socket(mut stream: UnixStream, spec: &SpawnSpec) -> Result<AttachedDaemonPty> {
    let mut payload = Vec::with_capacity(128);
    payload.extend_from_slice(&spec.cols.to_be_bytes());
    payload.extend_from_slice(&spec.lines.to_be_bytes());
    payload.extend_from_slice(&spec.cell_width.to_be_bytes());
    payload.extend_from_slice(&spec.cell_height.to_be_bytes());
    put_str(&mut payload, &spec.cwd.to_string_lossy());
    put_str(&mut payload, &spec.program);
    payload.extend_from_slice(&wire_len(spec.args.len()));
    for arg in &spec.args {
        put_str(&mut payload, arg);
    }
    payload.extend_from_slice(&wire_len(spec.env.len()));
    for (k, v) in &spec.env {
        put_str(&mut payload, k);
        put_str(&mut payload, v);
    }
    write_frame(&mut stream, TAG_SPAWN, &payload)?;
    let (tag, body) = read_frame(&mut stream)?;
    match tag {
        TAG_READY => attached(stream, &body, "malformed daemon ready payload"),
        TAG_ERROR => bail!(
            "pty-daemon failed to spawn shell: {}",
            String::from_utf8_lossy(&body)
        ),
        other => bail!("unexpected daemon spawn reply tag {other}"),
    }
}

#[cold]
pub fn attach_via_socket(
    mut stream: UnixStream,
    id: u64,
    cols: u16,
    lines: u16,
    cell_width: u16,
    cell_height: u16,
) -> Result<Option<AttachedDaemonPty>> {
    let mut payload = [0u8; 16];
    payload[0..8].copy_from_slice(&id.to_be_bytes());
    payload[8..10].copy_from_slice(&cols.to_be_bytes());
    payload[10..12].copy_from_slice(&lines.to_be_bytes());
    payload[12..14].copy_from_slice(&cell_width.to_be_bytes());
    payload[14..16].copy_from_slice(&cell_height.to_be_bytes());
    write_frame(&mut stream, TAG_ATTACH, &payload)?;
    let (tag, body) = read_frame(&mut stream)?;
    match tag {
        TAG_READY => attached(stream, &body, "malformed daemon attach payload").map(Some),
        TAG_NOT_FOUND => Ok(None),
        TAG_ERROR => bail!(
            "pty-daemon attach failed: {}",
            String::from_utf8_lossy(&body)
        ),
        other => bail!("unexpected daemon attach reply tag {other}"),
    }
}

#[cold]
pub fn kill_session(home: &Path, id: u64) {
    let sock = socket_path(home);
    let Ok(mut stream) = UnixStream::connect(&sock) else {
        return;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_millis(300)));
    let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
    let _ = write_frame(&mut stream, TAG_KILL, &id.to_be_bytes());
    let _ = read_frame(&mut stream);
}

/// Lists all sessions currently hosted by `--pty-daemon` on `home`.
pub fn list_sessions(home: &Path) -> Vec<DaemonSessionInfo> {
    let sock = socket_path(home);
    let Ok(mut stream) = UnixStream::connect(&sock) else {
        return Vec::new();
    };
    let _ = stream.set_write_timeout(Some(Duration::from_millis(300)));
    let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
    if write_frame(&mut stream, TAG_LIST, &[]).is_err() {
        return Vec::new();
    }
    match read_frame(&mut stream) {
        Ok((TAG_SESSIONS, payload)) => decode_sessions(&payload).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Splits daemon sessions into `(persistent_sessions, orphaned_helpers)` given the
/// session IDs currently persisted across workspaces (`Store::folder_terminals`).
/// Any currently attached session or session listed in `persistent_ids` is classified as
/// active/persistent; detached sessions missing from `persistent_ids` (or already exited)
/// are classified as orphaned helpers.
pub fn classify_sessions(
    home: &Path,
    persistent_ids: &[u64],
) -> (Vec<DaemonSessionInfo>, Vec<DaemonSessionInfo>) {
    let mut persistent = Vec::new();
    let mut orphaned = Vec::new();
    for info in list_sessions(home) {
        let kept = info.attached || (info.exited.is_none() && persistent_ids.contains(&info.id));
        if kept {
            persistent.push(info);
        } else {
            orphaned.push(info);
        }
    }
    (persistent, orphaned)
}

/// Terminates any detached, unreferenced (orphaned) daemon sessions and returns their IDs.
pub fn reap_orphaned_sessions(home: &Path, persistent_ids: &[u64]) -> Vec<u64> {
    let (_, orphaned) = classify_sessions(home, persistent_ids);
    let mut reaped = Vec::with_capacity(orphaned.len());
    for info in orphaned {
        kill_session(home, info.id);
        reaped.push(info.id);
    }
    reaped
}

#[expect(
    clippy::print_stderr,
    reason = "TINYEDITOR_TIMING logs persistent terminal session IDs vs reaped orphans"
)]
pub fn spawn_session_reconcile(
    home: std::path::PathBuf,
    store: Option<std::sync::Arc<tiny_config::Store>>,
    log: bool,
) {
    let Some(store) = store else {
        return;
    };
    std::thread::spawn(move || {
        let Ok(persisted) = store.all_persisted_terminal_ids() else {
            return;
        };
        let (persistent, _) = classify_sessions(&home, &persisted);
        let reaped = reap_orphaned_sessions(&home, &persisted);
        if log && (!persistent.is_empty() || !reaped.is_empty()) {
            let live_desc: Vec<String> = persistent
                .iter()
                .map(|s| format!("{}(pid={},attached={})", s.id, s.shell_pid, s.attached))
                .collect();
            eprintln!(
                "tinyeditor: pty-daemon sessions persistent=[{}] reaped_orphans={reaped:?}",
                live_desc.join(", "),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::server::InProcessDaemon;
    use super::*;

    #[test]
    fn daemon_session_survives_detach_buffers_output_and_reattaches_live_pid() {
        let dir = tempfile::TempDir::new().unwrap();
        let sock = socket_path(dir.path());
        let _daemon = InProcessDaemon::start(sock.clone()).unwrap();

        let stream1 = UnixStream::connect(&sock).unwrap();
        let mut attached1 = spawn_via_socket(
            stream1,
            &SpawnSpec {
                cwd: dir.path().to_path_buf(),
                program: "/bin/sh".to_owned(),
                args: Vec::new(),
                env: Vec::new(),
                cols: 80,
                lines: 24,
                cell_width: 8,
                cell_height: 16,
            },
        )
        .unwrap();
        let session_id = attached1.id;
        let orig_pid = attached1.shell_pid;

        attached1.write_input(b"printf 'SURVIVED_%s\\n' \"$$\"\n");
        attached1.detach();
        drop(attached1);

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut found_output = String::new();
        while std::time::Instant::now() < deadline {
            let stream2 = UnixStream::connect(&sock).unwrap();
            let attached2 = attach_via_socket(stream2, session_id, 100, 30, 8, 16)
                .unwrap()
                .expect("session must remain alive after detach");
            assert_eq!(attached2.shell_pid, orig_pid);
            found_output = String::from_utf8_lossy(&attached2.replay).into_owned();
            if found_output.contains(&format!("SURVIVED_{orig_pid}")) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            found_output.contains(&format!("SURVIVED_{orig_pid}")),
            "expected live shell PID output after detach/reattach, got: {found_output:?}"
        );

        kill_session(dir.path(), session_id);
        let stream3 = UnixStream::connect(&sock).unwrap();
        assert!(
            attach_via_socket(stream3, session_id, 80, 24, 8, 16)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn classify_and_reap_distinguish_persistent_sessions_from_orphaned_helpers() {
        let dir = tempfile::TempDir::new().unwrap();
        let sock = socket_path(dir.path());
        let _daemon = InProcessDaemon::start(sock.clone()).unwrap();
        let spec = SpawnSpec {
            cwd: dir.path().to_path_buf(),
            program: "/bin/sh".to_owned(),
            args: Vec::new(),
            env: Vec::new(),
            cols: 80,
            lines: 24,
            cell_width: 8,
            cell_height: 16,
        };

        let mut kept = spawn_via_socket(UnixStream::connect(&sock).unwrap(), &spec).unwrap();
        let mut orphan = spawn_via_socket(UnixStream::connect(&sock).unwrap(), &spec).unwrap();
        let (persistent_id, shell_pid) = (kept.id, kept.shell_pid);
        let orphan_id = orphan.id;

        kept.detach();
        orphan.detach();
        drop(kept);
        drop(orphan);
        std::thread::sleep(Duration::from_millis(25));

        let (persistent, orphaned) = classify_sessions(dir.path(), &[persistent_id]);
        assert_eq!(persistent.len(), 1);
        assert_eq!(
            (persistent[0].id, persistent[0].shell_pid),
            (persistent_id, shell_pid)
        );
        assert_eq!(orphaned.len(), 1);
        assert_eq!(orphaned[0].id, orphan_id);

        let reaped = reap_orphaned_sessions(dir.path(), &[persistent_id]);
        assert_eq!(reaped, vec![orphan_id]);
        let remaining = list_sessions(dir.path());
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, persistent_id);
        kill_session(dir.path(), persistent_id);
    }
}
