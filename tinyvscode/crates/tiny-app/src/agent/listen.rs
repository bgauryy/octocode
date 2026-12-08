//! The window's `MCP` sockets: one accept thread per bound workspace root (`LocalListener`),
//! stoppable on workspace close or eviction without leaking threads, capped at [`MAX_CONNECTIONS`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use anyhow::{Context as _, Result};
use tiny_agent::{LocalListener, LocalStream};

use super::Bridge;
use super::{ACCEPT_RETRY, MAX_CONNECTIONS, SOCKET_WRITE_TIMEOUT};

struct ConnectionSlot(Arc<AtomicUsize>);

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Owns all bound [`LocalListener`] endpoints for one workspace (`SingleFolder` or `MultiRoot`).
#[derive(Default)]
pub(crate) struct ListenerHandle {
    primary_socket: Option<PathBuf>,
    bound: HashMap<PathBuf, PathBuf>,
    stop: Arc<AtomicBool>,
    active: Arc<AtomicUsize>,
}

impl ListenerHandle {
    pub(crate) fn primary_socket(&self) -> Option<&Path> {
        self.primary_socket.as_deref()
    }

    pub(crate) fn ensure_bound(
        &mut self,
        home: &Path,
        roots: &[PathBuf],
        bridge: &Bridge,
    ) -> Result<()> {
        for (idx, root) in roots.iter().enumerate() {
            if self.bound.contains_key(root) {
                continue;
            }
            let sock_path = tiny_agent::socket::bind_path(home, root, std::process::id())?;
            spawn_one_listener(
                &sock_path,
                bridge.clone(),
                Arc::clone(&self.stop),
                Arc::clone(&self.active),
            )?;
            if idx == 0 && self.primary_socket.is_none() {
                self.primary_socket = Some(sock_path.clone());
            }
            self.bound.insert(root.clone(), sock_path);
        }
        Ok(())
    }

    pub(crate) fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for sock in self.bound.values() {
            let _ = LocalStream::connect(sock);
            let _ = std::fs::remove_file(sock);
        }
        self.stop = Arc::new(AtomicBool::new(false));
        self.primary_socket = None;
        self.bound.clear();
    }
}

impl Drop for ListenerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn spawn_one_listener(
    path: &Path,
    bridge: Bridge,
    stop: Arc<AtomicBool>,
    active: Arc<AtomicUsize>,
) -> Result<()> {
    let listener =
        LocalListener::bind(path).with_context(|| format!("listening on {}", path.display()))?;
    std::thread::Builder::new()
        .name("agent-accept".to_owned())
        .spawn(move || {
            loop {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let Ok(stream) = listener.accept() else {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    std::thread::sleep(ACCEPT_RETRY);
                    continue;
                };
                if active
                    .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                        (n < MAX_CONNECTIONS).then_some(n + 1)
                    })
                    .is_err()
                {
                    continue;
                }
                let slot = ConnectionSlot(Arc::clone(&active));
                let _ = stream.set_write_timeout(Some(SOCKET_WRITE_TIMEOUT));
                let mut conn_bridge = bridge.clone();
                let _ = std::thread::Builder::new()
                    .name("agent-connection".to_owned())
                    .spawn(move || {
                        let _slot = slot;
                        tiny_agent::mcp::serve_local(stream, &mut conn_bridge)
                    });
            }
        })
        .context("starting the agent socket's thread")?;
    Ok(())
}
