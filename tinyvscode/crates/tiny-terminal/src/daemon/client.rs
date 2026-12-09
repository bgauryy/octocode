//! The window's side of the daemon: connect (or start it), spawn or attach a session, and
//! exchange input, resizes and output with it.

#![cfg_attr(
    not(unix),
    expect(
        dead_code,
        reason = "cross-platform daemon client API awaiting non-Unix session wiring"
    )
)]

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tiny_config::ipc::LocalStream;

use super::wire::{
    DaemonSessionInfo, TAG_ATTACH, TAG_DETACH, TAG_ERROR, TAG_EXITED, TAG_FG_PROC, TAG_KILL,
    TAG_LIST, TAG_NOT_FOUND, TAG_PING, TAG_PONG, TAG_RAW_INPUT, TAG_RAW_OUTPUT, TAG_READY,
    TAG_RESIZE, TAG_SESSIONS, TAG_SPAWN, WIRE_VERSION, decode_ready, decode_sessions, put_str,
    read_frame, wire_len, write_frame, write_frame_until,
};
use super::{SpawnSpec, socket_path};

/// Write-only handle to an attached `--pty-daemon` session stream (input, resize, detach).
pub struct DaemonWriter(LocalStream);

impl DaemonWriter {
    /// For a writer whose owner must stay able to stop: a write waits on the daemon at most
    /// this long at a time, and [`Self::input_until`] / [`Self::resize_until`] ask their
    /// `give_up` between waits. The daemon stops reading while the program it feeds does.
    pub fn poll_writes(&self, every: Duration) {
        let _ = self.0.set_write_timeout(Some(every));
    }

    /// Sends input, however long the daemon takes, unless `give_up` says to stop. `false`:
    /// the stream is done for (it failed, or holds part of a frame).
    pub fn input_until(&mut self, bytes: &[u8], give_up: &mut dyn FnMut() -> bool) -> bool {
        write_frame_until(&mut self.0, TAG_RAW_INPUT, bytes, give_up)
    }

    /// As [`Self::input_until`], for a new size: columns, lines, cell width, cell height.
    pub fn resize_until(&mut self, to: [u16; 4], give_up: &mut dyn FnMut() -> bool) -> bool {
        write_frame_until(&mut self.0, TAG_RESIZE, &size(to), give_up)
    }

    /// Closes the stream for both sides: the daemon sees this window gone.
    pub fn close(&self) {
        let _ = self.0.shutdown();
    }

    pub fn detach(&mut self) {
        let _ = write_frame(&mut self.0, TAG_DETACH, &[]);
    }
}

/// A resize payload: columns, lines, cell width and cell height, big-endian.
fn size(of: [u16; 4]) -> [u8; 8] {
    let mut payload = [0u8; 8];
    for (slot, value) in payload.chunks_exact_mut(2).zip(of) {
        slot.copy_from_slice(&value.to_be_bytes());
    }
    payload
}

pub struct AttachedDaemonPty {
    pub id: u64,
    pub shell_pid: u32,
    pub initial_fg_proc: Option<String>,
    pub initial_exited: Option<i32>,
    pub replay: Vec<u8>,
    pub writer: DaemonWriter,
    pub reader: LocalStream,
}

pub enum DaemonFrame {
    Output(Vec<u8>),
    ForegroundProc(Option<String>),
    Exited,
}

pub fn read_daemon_frame(reader: &mut LocalStream) -> std::io::Result<DaemonFrame> {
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

pub(super) enum SocketProbe {
    LiveResponding,
    LiveUnresponsive,
    StaleOrMissing,
}

pub(super) fn probe_socket(sock: &Path) -> SocketProbe {
    for attempt in 0..2 {
        match LocalStream::connect(sock) {
            Ok(mut stream) => {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                if write_frame(&mut stream, TAG_PING, &[WIRE_VERSION]).is_ok() {
                    match read_frame(&mut stream) {
                        Ok((TAG_PONG, reply))
                            if reply.is_empty() || reply.as_slice() == [WIRE_VERSION] =>
                        {
                            return SocketProbe::LiveResponding;
                        }
                        Err(err)
                            if matches!(
                                err.kind(),
                                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                            ) =>
                        {
                            return SocketProbe::LiveUnresponsive;
                        }
                        _ if attempt == 0 => {
                            // Peer closed mid-ping (e.g. dying owner or transient fork-before-exec FD);
                            // re-probe once so a dead socket is reclaimed while a live listener stays protected.
                            std::thread::sleep(Duration::from_millis(10));
                            continue;
                        }
                        _ => return SocketProbe::LiveUnresponsive,
                    }
                }
                if attempt == 0 {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                return SocketProbe::LiveUnresponsive;
            }
            Err(err) => {
                let io_kind = err
                    .chain()
                    .find_map(|cause| cause.downcast_ref::<std::io::Error>())
                    .map(std::io::Error::kind);
                return match io_kind {
                    Some(
                        std::io::ErrorKind::PermissionDenied
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::WouldBlock,
                    ) => SocketProbe::LiveUnresponsive,
                    _ => SocketProbe::StaleOrMissing,
                };
            }
        }
    }
    SocketProbe::LiveUnresponsive
}

#[cfg(test)]
pub(super) fn ping_socket(sock: &Path) -> Result<()> {
    match probe_socket(sock) {
        SocketProbe::LiveResponding => Ok(()),
        SocketProbe::LiveUnresponsive => bail!("daemon socket connected but did not answer ping"),
        SocketProbe::StaleOrMissing => bail!("could not connect to daemon socket"),
    }
}

/// Connects immediately if a daemon socket is already up (`<0.2 ms`), without spawning.
pub fn try_connect(home: &Path) -> Option<LocalStream> {
    LocalStream::connect(&socket_path(home)).ok()
}

/// Connects to the running daemon on `home`, spawning `tinyeditor --pty-daemon` in its own
/// process group when running from `tinyeditor` and reaping the child handle off-thread.
#[cold]
pub fn connect_or_spawn(home: &Path) -> Result<LocalStream> {
    let sock = socket_path(home);
    if let Ok(stream) = LocalStream::connect(&sock) {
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
    let mut cmd = std::process::Command::new(&exe);
    cmd.arg("--pty-daemon")
        .env("TINYEDITOR_HOME", home)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW
        cmd.creation_flags(0x0800_0208);
    }
    let mut child = cmd
        .spawn()
        .context("could not spawn tinyeditor --pty-daemon")?;
    let _ = std::thread::Builder::new()
        .name("pty-daemon-reap".into())
        .spawn(move || {
            let _ = child.wait();
        });

    for wait_ms in [1u64, 2, 4, 8, 16, 32, 64, 120] {
        std::thread::sleep(Duration::from_millis(wait_ms));
        if let Ok(stream) = LocalStream::connect(&sock) {
            return Ok(stream);
        }
    }
    LocalStream::connect(&sock).context("timed out waiting for pty-daemon socket")
}

/// The handle of a session the daemon answered `TAG_READY` for.
fn attached(stream: LocalStream, body: &[u8], what: &'static str) -> Result<AttachedDaemonPty> {
    let (id, shell_pid, fg_proc, exited, replay) = decode_ready(body).context(what)?;
    let reader = stream.try_clone()?;
    Ok(AttachedDaemonPty {
        id,
        shell_pid,
        initial_fg_proc: fg_proc,
        initial_exited: exited,
        replay,
        writer: DaemonWriter(stream),
        reader,
    })
}

#[cold]
pub fn spawn_via_socket(mut stream: LocalStream, spec: &SpawnSpec) -> Result<AttachedDaemonPty> {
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
    mut stream: LocalStream,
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
    let Ok(mut stream) = LocalStream::connect(&sock) else {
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
    let Ok(mut stream) = LocalStream::connect(&sock) else {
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
