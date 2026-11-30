//! Persistent NDJSON stdio tool server (`octocode-mcp serve --stdio`) for
//! pinned host consumers (`@octocodeai/octocode-graph`).
//!
//! Keeps warm [`ToolRuntime`] instances (by optional `root` override) and one
//! shared [`LspClientPool`] across multiplexed JSON requests on stdin/stdout,
//! avoiding per-call OS process spawn, Mach-O/PE load, Tokio startup, config
//! disk reads, and snapshot re-decoding on every platform (Unix and Windows).

use crate::cli::output::Printed;
use octocode_contract_types::ErrorCode;
use octocode_engine::lsp::pool::LspClientPool;
use octocode_native::runtime::{Channel, HostOptions, RuntimeError, ToolRuntime};
use octocode_runtime_base::config::RuntimeSurface;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;

/// Largest NDJSON request line accepted on `--stdio` (16 MiB).
const MAX_STDIO_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Maximum distinct `root` overrides cached simultaneously in one worker.
const MAX_CACHED_ROOTS: usize = 4;

#[derive(Deserialize)]
struct StdioRequest {
    id: u64,
    tool: String,
    input: Value,
    #[serde(default)]
    root: Option<PathBuf>,
}

#[derive(Serialize)]
struct StdioReply {
    id: u64,
    exit: u8,
    stdout: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    stderr: Option<String>,
}

struct RuntimePool {
    lsp_pool: Arc<LspClientPool>,
    process_cwd: Option<PathBuf>,
    entries: Mutex<Vec<(Option<PathBuf>, Arc<ToolRuntime>)>>,
    building: octocode_io::flight::KeyedFlight<Option<PathBuf>, ()>,
}

impl RuntimePool {
    fn new() -> Self {
        Self {
            lsp_pool: Arc::default(),
            process_cwd: std::env::current_dir().ok(),
            entries: Mutex::new(Vec::new()),
            building: octocode_io::flight::KeyedFlight::transient(),
        }
    }

    async fn runtime_for(&self, root: &Option<PathBuf>) -> Result<Arc<ToolRuntime>, RuntimeError> {
        let ticket = self.building.join(root.clone());
        let _turn = ticket.turn().await;
        {
            let mut entries = self.entries.lock().await;
            if let Some(pos) = entries.iter().position(|(key, _)| key == root) {
                let entry = entries.remove(pos);
                let runtime = Arc::clone(&entry.1);
                entries.push(entry);
                return Ok(runtime);
            }
        }
        let host = build_host_options(root.clone());
        let lsp_pool = Arc::clone(&self.lsp_pool);
        let built = tokio::task::spawn_blocking(move || {
            ToolRuntime::from_host_with_lsp_pool(host, lsp_pool)
        })
        .await
        .map_err(|join_err| RuntimeError {
            code: ErrorCode::ExecutionFailed,
            message: format!("stdio runtime task failed: {join_err}"),
            payload: None,
            validation_issues: None,
        })??;
        let runtime = Arc::new(built);
        let evicted = {
            let mut entries = self.entries.lock().await;
            entries.retain(|(key, _)| key != root);
            entries.push((root.clone(), Arc::clone(&runtime)));
            (entries.len() > MAX_CACHED_ROOTS).then(|| entries.remove(0).1)
        };
        if let Some(old) = evicted
            && let Ok(owned) = Arc::try_unwrap(old)
        {
            owned.close().await;
        }
        Ok(runtime)
    }

    async fn close_all(&self) {
        let drained = {
            let mut entries = self.entries.lock().await;
            std::mem::take(&mut *entries)
        };
        for (_, runtime) in drained {
            if let Ok(owned) = Arc::try_unwrap(runtime) {
                owned.close().await;
            }
        }
    }
}

fn build_host_options(root: Option<PathBuf>) -> HostOptions {
    match root {
        None => HostOptions {
            surface: RuntimeSurface::Cli,
            ..HostOptions::default()
        },
        Some(rooted) => {
            let mut env: BTreeMap<String, String> = std::env::vars().collect();
            env.insert(
                "WORKSPACE_ROOT".to_owned(),
                rooted.to_string_lossy().into_owned(),
            );
            HostOptions {
                cwd: Some(rooted),
                env: Some(env),
                surface: RuntimeSurface::Cli,
                ..HostOptions::default()
            }
        }
    }
}

async fn handle_request(pool: &RuntimePool, req: StdioRequest) -> StdioReply {
    let effective_cwd = req.root.as_deref().or(pool.process_cwd.as_deref());
    let runtime = match pool.runtime_for(&req.root).await {
        Ok(rt) => rt,
        Err(error) => {
            let printed = Printed::finish(&req.tool, Err(error), true, &req.input, effective_cwd);
            return StdioReply {
                id: req.id,
                exit: printed.exit,
                stdout: printed.body,
                stderr: printed.error_text,
            };
        }
    };
    let req_id = format!("stdio-{}", req.id);
    let admission = match runtime.admit(req_id) {
        Ok(admitted) => admitted.requiring_persistent_continuations(),
        Err(error) => {
            let printed = Printed::finish(&req.tool, Err(error), true, &req.input, effective_cwd);
            return StdioReply {
                id: req.id,
                exit: printed.exit,
                stdout: printed.body,
                stderr: printed.error_text,
            };
        }
    };
    let query = req.input.clone();
    let result = runtime
        .execute(admission, req.tool.clone(), req.input, Channel::Cli)
        .await;
    let printed = Printed::finish(&req.tool, result, true, &query, effective_cwd);
    StdioReply {
        id: req.id,
        exit: printed.exit,
        stdout: printed.body,
        stderr: printed.error_text,
    }
}

/// Run the multiplexed NDJSON tool loop until stdin closes.
pub(in crate::cli) async fn run() -> u8 {
    octocode_engine::memory::MEMORY.sweep_expired_while_running();
    let pool = Arc::new(RuntimePool::new());
    let writer = Arc::new(Mutex::new(tokio::io::stdout()));
    let mut reader = BufReader::new(tokio::io::stdin());
    let mut tasks = tokio::task::JoinSet::new();
    let mut buf = Vec::new();

    loop {
        buf.clear();
        let read = (&mut reader)
            .take((MAX_STDIO_LINE_BYTES + 1) as u64)
            .read_until(b'\n', &mut buf)
            .await;
        let n = match read {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        if n > MAX_STDIO_LINE_BYTES {
            // Drain the oversized line up to '\n' and continue.
            if !buf.ends_with(b"\n") {
                let mut sink = Vec::new();
                while reader
                    .read_until(b'\n', &mut sink)
                    .await
                    .is_ok_and(|k| k > 0)
                {
                    let done = sink.ends_with(b"\n");
                    sink.clear();
                    if done {
                        break;
                    }
                }
            }
            continue;
        }
        let line = match std::str::from_utf8(&buf) {
            Ok(s) => s.trim(),
            Err(_) => continue,
        };
        if line.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<StdioRequest>(line) else {
            continue;
        };
        let pool_ref = Arc::clone(&pool);
        let writer_ref = Arc::clone(&writer);
        tasks.spawn(async move {
            let reply = handle_request(&pool_ref, req).await;
            if let Ok(mut encoded) = serde_json::to_vec(&reply) {
                encoded.push(b'\n');
                let mut out = writer_ref.lock().await;
                let _ = out.write_all(&encoded).await;
                let _ = out.flush().await;
            }
        });
    }

    while tasks.join_next().await.is_some() {}
    pool.close_all().await;
    0
}
