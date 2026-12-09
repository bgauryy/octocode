//! Persistent PTY daemon (`tinyeditor --pty-daemon`) and cold scrollback snapshot codec.
//!
//! Architecture:
//! - Live processes survive window close/restarts over `<TINYEDITOR_HOME>/run/pty-daemon.sock`
//!   (`0700` Unix domain socket on Unix, authenticated `127.0.0.1` loopback endpoint on Windows).
//!   Detaching on window close closes only the IPC stream without terminating the shell; explicit
//!   tab close (`Kill`) terminates the PTY and reaps the child.
//! - Each daemon session retains a bounded `512 KiB` raw output replay ringbuffer so reattaching
//!   reconstructs the terminal grid, ANSI colors, alternate-screen TUI state and inline images
//!   in milliseconds.
//! - Zero `serde`/`serde_json` overhead: uses a compact length-prefixed binary wire protocol.
//!
//! Modules: `wire` (frames and payloads), `server`, `session` and `session_pty` (the daemon and
//! its PTY sessions), `client` (the window's side), `foreground` (the foreground process name)
//! and `snapshot` (cold scrollback text).

#![forbid(unsafe_code)]

mod client;
#[cfg(test)]
#[cfg(unix)]
mod defect_tests;
mod foreground;
pub mod in_process;
mod server;
mod session;
mod session_pty;
mod snapshot;
mod subscriber;
#[cfg(test)]
mod tests;
mod wire;

use std::path::{Path, PathBuf};

pub use client::reap_orphaned_sessions;
#[cfg_attr(
    not(unix),
    expect(
        unused_imports,
        reason = "re-exported for cross-platform daemon clients; Windows session wiring consumes progressively"
    )
)]
pub use client::{
    AttachedDaemonPty, DaemonFrame, DaemonWriter, attach_via_socket, connect_or_spawn,
    kill_session, list_sessions, read_daemon_frame, spawn_session_reconcile, spawn_via_socket,
    try_connect,
};
#[cfg_attr(
    not(unix),
    expect(
        unused_imports,
        reason = "foreground resolver is invoked by Unix PTY readers"
    )
)]
pub use foreground::{
    ForegroundResolver, ForegroundUpdate, inspect_foreground_process, poll_foreground_pid,
};
pub use server::run_daemon;
pub use snapshot::{decode_cold_snapshot, encode_cold_snapshot};

#[cfg_attr(
    not(unix),
    expect(
        dead_code,
        reason = "used by daemon::spawn_via_socket; Windows session wiring consumes progressively"
    )
)]
pub struct SpawnSpec {
    pub cwd: PathBuf,
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub lines: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

pub fn socket_path(home: &Path) -> PathBuf {
    let preferred = home.join("run").join("pty-daemon.sock");
    if preferred.as_os_str().as_encoded_bytes().len() <= tiny_config::ipc::socket::MAX_SOCKET_PATH {
        return preferred;
    }
    #[cfg(unix)]
    {
        if let Ok(run_dir) = tiny_config::ipc::socket::create_run_dir(home)
            && let Ok(meta) = std::fs::metadata(&run_dir)
        {
            let uid = tiny_config::ipc::socket::owner(&meta);
            let dir = tiny_config::ipc::socket::fallback_dir(
                Path::new(tiny_config::ipc::socket::FALLBACK_BASE),
                uid,
            );
            if tiny_config::ipc::socket::create_private_dir(&dir, uid).is_ok() {
                let canon = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
                let hash = tiny_config::ipc::socket::root_hash(&canon);
                return dir.join(format!("pty-{hash}.sock"));
            }
        }
    }
    let hash = tiny_config::ipc::socket::fnv1a64(home.to_string_lossy().as_bytes());
    std::env::temp_dir().join(format!("te-pty-{hash:016x}.sock"))
}
