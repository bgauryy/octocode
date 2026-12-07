//! The window's socket: one thread per connection, at most [`MAX_CONNECTIONS`] at once.

use std::path::Path;
#[cfg(unix)]
use std::sync::Arc;
#[cfg(unix)]
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context as _, Result};

use super::Bridge;
#[cfg(unix)]
use super::{ACCEPT_RETRY, MAX_CONNECTIONS, SOCKET_WRITE_TIMEOUT};

#[cfg(unix)]
struct ConnectionSlot(Arc<AtomicUsize>);

#[cfg(unix)]
impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(unix)]
pub(super) fn listen(path: &Path, bridge: Bridge) -> Result<()> {
    use std::os::unix::net::UnixListener;
    // `bind_path` already removed a leftover file at this path (a gone process with this pid).
    let listener =
        UnixListener::bind(path).with_context(|| format!("listening on {}", path.display()))?;
    let active = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new()
        .name("agent-accept".to_owned())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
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
                let mut bridge = bridge.clone();
                // A connection that cannot get a thread is dropped; its client sees it closed.
                let _ = std::thread::Builder::new()
                    .name("agent-connection".to_owned())
                    .spawn(move || {
                        let _slot = slot;
                        tiny_agent::mcp::serve_unix(stream, &mut bridge)
                    });
            }
        })
        .context("starting the agent socket's thread")?;
    Ok(())
}

#[cfg(not(unix))]
pub(super) fn listen(_path: &Path, _bridge: Bridge) -> Result<()> {
    bail!("the tinyeditor MCP server needs Unix sockets, which this platform does not have")
}
