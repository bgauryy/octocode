//! In-process `--pty-daemon` test harness stopped cleanly on `Drop`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use tiny_config::ipc::{LocalListener, LocalStream};

use super::server::{DaemonState, serve_listener};

/// A daemon serving `sock` on a thread of the test process, stopped on drop.
pub struct InProcessDaemon {
    sock: PathBuf,
    #[cfg(all(test, unix))]
    state: Arc<DaemonState>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl InProcessDaemon {
    pub fn start(sock: PathBuf) -> Result<Self> {
        Self::start_with(sock, LocalListener::bind)
    }

    #[cfg(test)]
    pub(super) fn start_loopback(sock: PathBuf) -> Result<Self> {
        Self::start_with(sock, LocalListener::bind_loopback_token)
    }

    #[cfg(all(test, unix))]
    pub(super) fn kill_signals(&self) -> u32 {
        self.state.kill_signals()
    }

    fn start_with(
        sock: PathBuf,
        bind: impl FnOnce(&Path) -> Result<LocalListener>,
    ) -> Result<Self> {
        #[cfg(all(test, unix))]
        let state = Arc::new(DaemonState::new());
        #[cfg(all(test, unix))]
        let state_bg = Arc::clone(&state);
        #[cfg(not(all(test, unix)))]
        let state_bg = Arc::new(DaemonState::new());
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let sock_bg = sock.clone();
        if let Some(parent) = sock.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _ = std::fs::remove_file(&sock);
        let listener = bind(&sock)?;
        let join = std::thread::Builder::new()
            .name("test-pty-daemon".into())
            .spawn(move || serve_listener(&listener, &sock_bg, &state_bg, Some(&stop_bg)))?;
        Ok(Self {
            sock,
            #[cfg(all(test, unix))]
            state,
            stop,
            join: Some(join),
        })
    }
}

impl Drop for InProcessDaemon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = LocalStream::connect(&self.sock);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        let _ = std::fs::remove_file(&self.sock);
    }
}
