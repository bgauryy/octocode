//! Persistent PTY daemon (`tinyeditor --pty-daemon`) and cold scrollback snapshot codec.
//!
//! Architecture:
//! - Live processes survive window close/restarts over `<TINYEDITOR_HOME>/run/pty-daemon.sock`
//!   (`0700` directory). Detaching on window close closes only the Unix socket without sending
//!   `SIGHUP`; explicit tab close (`Kill`) terminates the PTY and reaps the child.
//! - Each daemon session retains a bounded `512 KiB` raw output replay ringbuffer so reattaching
//!   reconstructs the terminal grid, ANSI colors, alternate-screen TUI state and inline images
//!   in milliseconds.
//! - Zero `serde`/`serde_json` overhead: uses a compact length-prefixed binary wire protocol.
//!
//! Modules: `wire` (frames and payloads), `server` and `session` (the daemon and its PTY
//! sessions), `client` (the window's side), `foreground` (the foreground process name) and
//! `snapshot` (cold scrollback text).

#![forbid(unsafe_code)]

#[cfg(unix)]
mod client;
mod foreground;
#[cfg(unix)]
mod server;
#[cfg(unix)]
mod session;
mod snapshot;
#[cfg(unix)]
mod wire;

use std::path::{Path, PathBuf};

#[cfg(not(unix))]
use anyhow::{Result, bail};

#[cfg(unix)]
pub use client::{
    AttachedDaemonPty, DaemonFrame, attach_via_socket, connect_or_spawn, kill_session,
    list_sessions, read_daemon_frame, reap_orphaned_sessions, spawn_session_reconcile,
    spawn_via_socket, try_connect,
};
pub use foreground::{ForegroundUpdate, inspect_foreground_process};
#[cfg(unix)]
pub use server::run_daemon;
pub use snapshot::{decode_cold_snapshot, encode_cold_snapshot};

#[cfg(not(unix))]
pub fn spawn_session_reconcile(
    _home: std::path::PathBuf,
    _store: Option<std::sync::Arc<tiny_config::Store>>,
    _log: bool,
) {
}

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
    if preferred.as_os_str().len() <= 96 {
        return preferred;
    }
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &b in home.to_string_lossy().as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let user = std::env::var("USER").unwrap_or_else(|_| "u".to_owned());
    let mut uhash = 0xcbf2_9ce4_8422_2325u64;
    for &b in user.as_bytes() {
        uhash ^= u64::from(b);
        uhash = uhash.wrapping_mul(0x0100_0000_01b3);
    }
    std::env::temp_dir()
        .join(format!("te-pty-{uhash:08x}"))
        .join(format!("d-{hash:016x}.sock"))
}

#[cfg(not(unix))]
pub fn run_daemon(_home: &Path) -> Result<()> {
    bail!("--pty-daemon is only supported on Unix systems")
}

#[cfg(not(unix))]
pub fn kill_session(_home: &Path, _id: u64) {}
