//! `octocode-mcp mcp`: the MCP server over stdio. One native process serves
//! both protocol eras (a 2025-era client opens with `initialize`, a
//! 2026-07-28 client with `server/discover`) from the contract embedded in
//! this binary, so there is no second artifact to drift from the runtime.
mod handler;
mod listing;
mod progress;
mod reply;
pub(super) mod resources;
mod warm;

use handler::Handler;
use octocode_native::runtime::{HostOptions, ToolRuntime};
use octocode_runtime_base::config::RuntimeSurface;
pub(super) use reply::{off_reactor, reply};
use rmcp::ServiceExt;
use serde_json::{Value, json};
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use warm::Warm;

/// How long a failed start waits for the client's first request.
const STARTUP_FAILURE_REPLY: Duration = Duration::from_secs(10);
/// How long shutdown waits for in-flight requests to unwind.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);

/// The MCP server's runtime host: this process's environment and directory.
pub(super) fn mcp_host() -> HostOptions {
    HostOptions {
        surface: RuntimeSurface::Mcp,
        ..HostOptions::default()
    }
}

/// A failed start answers the client's first request (its `initialize`) with
/// the reason, then exits, so the client shows why instead of a closed
/// connection. stderr keeps the same line for logs.
async fn fail_startup(message: &str) -> ! {
    use std::io::IsTerminal as _;
    let scrubbed = octocode_runtime_base::security::scrub_error_text(message);
    eprintln!("{scrubbed}");
    if std::io::stdin().is_terminal() {
        std::process::exit(1);
    }
    const MAX_STARTUP_LINE_BYTES: u64 = 64 * 1024;
    let reply = async {
        let mut reader = BufReader::new(tokio::io::stdin());
        loop {
            let mut line = String::new();
            let read = {
                use tokio::io::AsyncReadExt as _;
                let mut bounded = (&mut reader).take(MAX_STARTUP_LINE_BYTES + 1);
                bounded.read_line(&mut line).await
            };
            let Ok(bytes) = read else { break };
            if bytes == 0 || bytes as u64 > MAX_STARTUP_LINE_BYTES {
                break;
            }
            let id = serde_json::from_str::<Value>(&line)
                .ok()
                .and_then(|request| request.get("id").cloned())
                .filter(|id| id.is_string() || id.is_number());
            if let Some(id) = id {
                let error = json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32603, "message": scrubbed}});
                let mut stdout = std::io::stdout().lock();
                let _ = writeln!(stdout, "{error}").and_then(|()| stdout.flush());
                return;
            }
        }
    };
    let _ = tokio::time::timeout(STARTUP_FAILURE_REPLY, reply).await;
    // The stdin reader thread cannot be cancelled: leave without joining it.
    std::process::exit(1)
}

/// Resolves on the first SIGINT, SIGTERM or SIGHUP.
async fn termination() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut term), Ok(mut int), Ok(mut hup)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
            signal(SignalKind::hangup()),
        ) else {
            return std::future::pending().await;
        };
        tokio::select! {
            _ = term.recv() => {},
            _ = int.recv() => {},
            _ = hup.recv() => {},
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

/// Serve until the client closes stdin or the process is told to stop, then
/// cancel what is in flight and close the runtime, waiting at most the
/// grace period for it to unwind.
pub(super) async fn run() -> ! {
    // Only `octocode-mcp` serves MCP: the graph distribution's selector
    // has no `mcp` command, so its graph tools are never listed.
    let package = super::ToolPackage::Research;
    octocode_engine::memory::MEMORY.sweep_expired_while_running();
    let runtime = match ToolRuntime::from_host(mcp_host()) {
        Ok(runtime) => Arc::new(runtime),
        Err(error) => {
            fail_startup(&format!("Server initialization failed: {}", error.message)).await
        }
    };
    // Before the tool list: it names the languages whose server resolves.
    super::keep_facts_for(&runtime);
    let warm = Arc::new(Warm::resolve(runtime.config()));
    let handler =
        octocode_runtime_base::contracts::mcp_presentation()
            .map_err(str::to_owned)
            .and_then(|presentation| {
                let mut listing = listing::build(presentation, &package.select(runtime.catalog()))?;
                listing.instructions.push_str(
                    &octocode_runtime_base::contracts::setting_instructions(presentation, |path| {
                        let field = octocode_runtime_base::config::CONFIG_FIELDS
                            .iter()
                            .find(|field| field.path == path)?;
                        octocode_runtime_base::config::setting_report(runtime.config(), field).value
                    }),
                );
                Ok(listing)
            })
            .and_then(|listing| Handler::new(Arc::clone(&runtime), Arc::clone(&warm), listing));
    let handler = match handler {
        Ok(handler) => handler,
        Err(message) => fail_startup(&format!("Server initialization failed: {message}")).await,
    };
    let service = match handler.serve(rmcp::transport::stdio_pipes()).await {
        Ok(service) => service,
        Err(error) => {
            eprintln!("[octocode-mcp] transport: {error}");
            runtime.close().await;
            std::process::exit(1)
        }
    };
    // GitHub tools still answer without a token, anonymously: the user's log
    // says so once the client is connected (the lookup reads the keychain and
    // may run `gh`, so it never delays `initialize`), and every anonymous
    // GitHub reply tells the agent.
    let check = Arc::clone(&runtime);
    tokio::spawn(async move {
        if check.github_token_found().await == Some(false) {
            for line in super::token_notice::startup_notice() {
                eprintln!("[octocode-mcp] {line}");
            }
        }
    });
    // `serve` returns once `initialize` is answered (rmcp sends the reply
    // first): warm the workspace's language servers in the background for
    // the session's first lspSearch.
    let prewarm = Arc::clone(&runtime);
    tokio::spawn(async move { warm.prewarm(&prewarm).await });
    let stop = service.cancellation_token();
    tokio::spawn(async move {
        termination().await;
        stop.cancel();
    });
    let _ = service.waiting().await;
    if tokio::time::timeout(SHUTDOWN_GRACE, runtime.close())
        .await
        .is_err()
    {
        eprintln!("[octocode-mcp] shutdown: in-flight requests did not unwind in time");
    }
    // Where stdin is not a reactor pipe (every platform but Linux, and any
    // stream that is not a FIFO), its blocking reader thread cannot be
    // cancelled: dropping the runtime would wait for it, so the process ends
    // here.
    std::process::exit(0)
}
