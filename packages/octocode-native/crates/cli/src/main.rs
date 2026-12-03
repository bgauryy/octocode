#![cfg_attr(
    not(test),
    warn(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
    )
)]

mod cli;

#[cfg(target_env = "musl")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

// The CLI is a short-lived, IO-bound process: CPU-parallel work lives in the
// engine's `rayon` pools, not on tokio
// worker threads. A multi-thread runtime would spawn one worker per core per
// invocation only to leave them idle, so the CLI drives a single-threaded
// reactor; `octocode-mcp mcp` serves on it too.
#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    match cli::parse_args() {
        Ok(args) => std::process::ExitCode::from(cli::run(args).await),
        Err(code) => std::process::ExitCode::from(code),
    }
}
