//! An HTTP connector that needs the editor's environment stays in the editor process.
//! The agent receives a private local transport to this single approved server.
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;
use std::io::{BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tiny_config::{McpServerSpec, PersonalSettings};

use crate::{LocalListener, LocalStream};

const MAX_RELAY_CONNECTIONS: usize = 32;

pub struct Relay {
    _dir: tempfile::TempDir,
    pub endpoint: PathBuf,
    state: Arc<State>,
}

#[derive(Default)]
struct State {
    stopping: AtomicBool,
    clients: Mutex<HashMap<u64, LocalStream>>,
}

impl Relay {
    pub fn start(home: &Path, id: String, spec: McpServerSpec) -> Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("mcp-relay-")
            .tempdir_in(home)?;
        let endpoint = dir.path().join("endpoint");
        // A token-protected loopback endpoint works for long profile paths on all platforms.
        let listener = LocalListener::bind_loopback_token(&endpoint)?;
        let state = Arc::new(State::default());
        let running = Arc::clone(&state);
        let home = home.to_path_buf();
        std::thread::Builder::new()
            .name("mcp-connector".into())
            .spawn(move || {
                let mut seq = 0u64;
                while !running.stopping.load(Ordering::Acquire) {
                    let Ok(client) = listener.accept() else {
                        continue;
                    };
                    let mut clients = running.clients.lock().expect("MCP client registry");
                    if running.stopping.load(Ordering::Acquire) {
                        break;
                    }
                    if clients.len() >= MAX_RELAY_CONNECTIONS {
                        continue;
                    }
                    let Ok(handle) = client.try_clone() else {
                        continue;
                    };
                    seq = seq.wrapping_add(1);
                    let key = seq;
                    clients.insert(key, handle);
                    drop(clients);
                    let active = Arc::clone(&running);
                    let (home, id, spec) = (home.clone(), id.clone(), spec.clone());
                    let result =
                        std::thread::Builder::new()
                            .name("mcp-http".into())
                            .spawn(move || {
                                let _ = serve(client, &home, &id, &spec, &active);
                                active
                                    .clients
                                    .lock()
                                    .expect("MCP client registry")
                                    .remove(&key);
                            });
                    if result.is_err() {
                        running
                            .clients
                            .lock()
                            .expect("MCP client registry")
                            .remove(&key);
                    }
                }
            })?;
        Ok(Self {
            _dir: dir,
            endpoint,
            state,
        })
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.state.stopping.store(true, Ordering::Release);
        for client in self
            .state
            .clients
            .lock()
            .expect("MCP client registry")
            .values()
        {
            let _ = client.shutdown();
        }
        // Wake the listener before the endpoint descriptor is removed.
        let _ = LocalStream::connect(&self.endpoint);
    }
}

fn serve(
    mut client: LocalStream,
    home: &Path,
    id: &str,
    spec: &McpServerSpec,
    state: &State,
) -> Result<()> {
    let reader = BufReader::new(client.try_clone()?);
    let result = crate::remote_mcp::run_io(
        spec.url.as_deref().context("Missing MCP URL")?,
        || {
            ensure!(
                !state.stopping.load(Ordering::Acquire),
                "Connector was revoked"
            );
            PersonalSettings::load(home)?.resolve_server_secret(id, spec)
        },
        reader,
        &mut client,
        true,
    );
    let _ = client.shutdown();
    result
}

pub fn connect(endpoint: &Path) -> Result<()> {
    let mut socket = LocalStream::connect(endpoint)?;
    let mut writer = socket.try_clone()?;
    std::thread::Builder::new()
        .name("mcp-relay-input".into())
        .spawn(move || {
            let _ = std::io::copy(&mut std::io::stdin().lock(), &mut writer);
            let _ = writer.flush();
            let _ = writer.shutdown_write();
        })?;
    std::io::copy(&mut socket, &mut std::io::stdout().lock())?;
    Ok(())
}
