use super::*;
use serde_json::json;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

struct StdioFixture {
    _repo: tempfile::TempDir,
    root: PathBuf,
}

impl StdioFixture {
    fn new() -> Self {
        let repo = tempfile::tempdir().expect("repo");
        std::fs::create_dir_all(repo.path().join(".git")).expect("git");
        std::fs::write(
            repo.path().join("lib.rs"),
            "pub fn alpha() -> usize { 42 }\n",
        )
        .expect("lib.rs");
        let root = repo.path().canonicalize().expect("canonical");
        Self { _repo: repo, root }
    }

    fn search_line(&self, id: u64) -> String {
        let mut line = json!({
            "id": id,
            "tool": "localSearch",
            "input": { "queries": [{ "matchString": ["alpha"], "path": "." }] },
            "root": self.root,
        })
        .to_string();
        line.push('\n');
        line
    }
}

/// Completed tasks in `JoinSet` must be reaped continuously while `stdin` stays
/// open so long-lived `serve --stdio` sessions do not leak task slots until EOF.
#[tokio::test]
async fn completed_tasks_are_reaped_while_stdin_stays_open() {
    let fixture = StdioFixture::new();
    let (mut client_in, server_in) = tokio::io::duplex(64 * 1024);
    let (server_out, client_out) = tokio::io::duplex(256 * 1024);
    let mut replies = BufReader::new(client_out);

    let pool = Arc::new(RuntimePool::new());
    let task_len = Arc::new(AtomicUsize::new(0));
    let task_len_obs = Arc::clone(&task_len);

    let server = tokio::spawn(async move {
        serve_stdio(
            server_in,
            server_out,
            pool,
            MAX_STDIO_LINE_BYTES,
            MAX_QUEUED_BYTES,
            std::future::pending::<()>(),
            Some(task_len_obs),
        )
        .await
    });

    for id in 1..=12 {
        client_in
            .write_all(fixture.search_line(id).as_bytes())
            .await
            .expect("write request");
    }
    client_in.flush().await.expect("flush");

    for _ in 1..=12 {
        let mut line = String::new();
        let n = replies.read_line(&mut line).await.expect("read reply");
        assert!(n > 0, "expected reply line");
        let parsed: Value = serde_json::from_str(&line).expect("json reply");
        assert_eq!(parsed["exit"], 0, "{parsed}");
    }

    // `client_in` is STILL OPEN: yield so the server loop can reap finished tasks.
    for _ in 0..16 {
        if task_len.load(Ordering::Acquire) == 0 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(
        task_len.load(Ordering::Acquire),
        0,
        "JoinSet leaked completed tasks while stdin remained open"
    );

    drop(client_in);
    assert_eq!(server.await.expect("server task"), 0);
}

/// `100` pipelined NDJSON requests must all succeed via `Semaphore(64)`
/// backpressure (`0` `busy` rejections) without head-of-line blocking an
/// oversized frame sent right behind them.
#[tokio::test]
async fn hundred_pipelined_requests_succeed_via_backpressure_with_zero_busy_errors() {
    let fixture = StdioFixture::new();
    let (mut client_in, server_in) = tokio::io::duplex(512 * 1024);
    let (server_out, client_out) = tokio::io::duplex(1024 * 1024);
    let mut replies = BufReader::new(client_out);

    let gate = AdmitGate::new(true);
    let mut pool_inner = RuntimePool::new();
    pool_inner.admit_gate = Some(Arc::clone(&gate));
    let pool = Arc::new(pool_inner);

    let limit = 4096;
    let server = tokio::spawn(async move {
        serve_stdio(
            server_in,
            server_out,
            pool,
            limit,
            MAX_QUEUED_BYTES,
            std::future::pending::<()>(),
            None,
        )
        .await
    });

    // Pipeline 100 valid requests plus 1 oversized frame (id = 999) behind them.
    let mut batch = String::new();
    for id in 1..=100 {
        batch.push_str(&fixture.search_line(id));
    }
    let oversized = format!(
        "{{\"id\":999,\"tool\":\"localSearch\",\"input\":{{\"pad\":\"{}\"}}}}\n",
        "x".repeat(limit + 256)
    );
    batch.push_str(&oversized);
    client_in
        .write_all(batch.as_bytes())
        .await
        .expect("write burst");
    client_in.flush().await.expect("flush burst");

    // Wait until the first 64 requests have entered `handle_request`.
    while gate.admitted.load(Ordering::Acquire) < 64 {
        let notified = gate.entered.notified();
        if gate.admitted.load(Ordering::Acquire) >= 64 {
            break;
        }
        tokio::time::timeout(Duration::from_secs(5), notified)
            .await
            .expect("64 requests admitted");
    }

    // Release the gate so all 100 requests complete.
    gate.hold.store(false, Ordering::Release);
    gate.release.notify_waiters();
    drop(client_in);

    let mut seen_ok = 0usize;
    let mut seen_oversized_err = false;
    loop {
        let mut line = String::new();
        let n = tokio::time::timeout(Duration::from_secs(10), replies.read_line(&mut line))
            .await
            .expect("reply did not hang")
            .expect("read reply");
        if n == 0 {
            break;
        }
        let reply: Value = serde_json::from_str(&line).expect("json reply");
        if reply["id"] == 999 {
            assert_ne!(reply["exit"], 0, "oversized frame must return error exit");
            seen_oversized_err = true;
        } else {
            assert_eq!(
                reply["exit"], 0,
                "expected 0 busy errors across 100 pipelined requests, got: {reply}"
            );
            seen_ok += 1;
        }
    }

    assert_eq!(
        seen_ok, 100,
        "all 100 valid pipelined requests must succeed"
    );
    assert!(
        seen_oversized_err,
        "oversized line must receive an error StdioReply"
    );
    assert!(
        gate.peak_in_flight.load(Ordering::Acquire) <= 64,
        "in-flight execution exceeded Semaphore(64): {}",
        gate.peak_in_flight.load(Ordering::Acquire)
    );
    assert_eq!(server.await.expect("server task"), 0);
}

/// Oversized and malformed NDJSON frames must return structured error
/// `StdioReply` messages echoing any top-level numeric or string `"id"` rather
/// than silently dropping frames and stranding multiplexed callers.
#[tokio::test]
async fn oversized_and_malformed_lines_emit_structured_error_replies_without_stranding_callers() {
    let fixture = StdioFixture::new();
    let (mut client_in, server_in) = tokio::io::duplex(64 * 1024);
    let (server_out, client_out) = tokio::io::duplex(64 * 1024);
    let mut replies = BufReader::new(client_out);

    let pool = Arc::new(RuntimePool::new());
    let limit = 512;
    let server = tokio::spawn(async move {
        serve_stdio(
            server_in,
            server_out,
            pool,
            limit,
            MAX_QUEUED_BYTES,
            std::future::pending::<()>(),
            None,
        )
        .await
    });

    // 1. Oversized frame with numeric id = 77.
    let oversized = format!(
        "{{\"id\":77,\"tool\":\"localSearch\",\"input\":{{\"pad\":\"{}\"}}}}\n",
        "a".repeat(limit + 128)
    );
    // 2. Malformed JSON with string id = "req-bad".
    let malformed_str_id = "{\"id\":\"req-bad\",\"tool\":\"localSearch\",\"input\":broken}\n";
    // 3. Malformed JSON with nested input.id = 999 before top-level id = 42.
    let nested_before_top = "{\"input\":{\"id\":999},\"id\":42,\"tool\":broken}\n";
    // 4. Garbage frame with no id.
    let garbage = "not-json-at-all\n";
    // 5. Valid request after all bad frames to prove framing recovered cleanly.
    let valid = fixture.search_line(88);

    for frame in [
        oversized.as_str(),
        malformed_str_id,
        nested_before_top,
        garbage,
    ] {
        client_in
            .write_all(frame.as_bytes())
            .await
            .expect("write frame");
    }
    // 5. Invalid UTF-8 line with a valid top-level numeric id -> id: 55.
    client_in
        .write_all(b"{\"id\":55,\"bad\":\xff\xfe}\n")
        .await
        .expect("write invalid utf8 frame");
    client_in
        .write_all(valid.as_bytes())
        .await
        .expect("write valid frame");
    drop(client_in);

    let mut collected = Vec::new();
    loop {
        let mut line = String::new();
        let n = tokio::time::timeout(Duration::from_secs(5), replies.read_line(&mut line))
            .await
            .expect("did not hang")
            .expect("read");
        if n == 0 {
            break;
        }
        collected.push(serde_json::from_str::<Value>(&line).expect("json"));
    }

    assert_eq!(
        collected.len(),
        6,
        "expected 5 error replies + 1 valid reply: {collected:?}"
    );
    assert_eq!(collected[0]["id"], json!(77));
    assert_ne!(collected[0]["exit"], json!(0));
    assert!(
        collected[0]["stdout"]
            .as_str()
            .is_some_and(|s| s.contains("invalidInput")),
        "{}",
        collected[0]
    );

    assert_eq!(collected[1]["id"], json!("req-bad"));
    assert_ne!(collected[1]["exit"], json!(0));

    assert_eq!(
        collected[2]["id"],
        json!(42),
        "must extract top-level id, never nested input.id"
    );
    assert_ne!(collected[2]["exit"], json!(0));

    assert_eq!(collected[3]["id"], Value::Null);
    assert_ne!(collected[3]["exit"], json!(0));

    assert_eq!(collected[4]["id"], json!(55));
    assert_ne!(collected[4]["exit"], json!(0));

    assert_eq!(collected[5]["id"], json!(88));
    assert_eq!(collected[5]["exit"], json!(0));

    assert_eq!(server.await.expect("server"), 0);
}

struct BrokenPipeWriter;

impl AsyncWrite for BrokenPipeWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        _buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Poll::Ready(Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe)))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe)))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// Both `SIGTERM`/shutdown signals and stdout `BrokenPipe` must exit the read
/// loop while `stdin` is still open and invoke `pool.close_all()` so warm
/// runtimes and child language servers shut down cleanly.
#[tokio::test]
async fn sigterm_and_broken_pipe_drain_and_close_all_runtimes() {
    let fixture = StdioFixture::new();

    // Case 1: Shutdown signal (`SIGTERM` / `ctrl_c`) while `stdin` stays open.
    {
        let (mut client_in, server_in) = tokio::io::duplex(64 * 1024);
        let (server_out, client_out) = tokio::io::duplex(64 * 1024);
        let mut replies = BufReader::new(client_out);
        let (sig_tx, sig_rx) = tokio::sync::oneshot::channel::<()>();

        let pool = Arc::new(RuntimePool::new());
        let pool_check = Arc::clone(&pool);
        let server = tokio::spawn(async move {
            serve_stdio(
                server_in,
                server_out,
                pool,
                MAX_STDIO_LINE_BYTES,
                MAX_QUEUED_BYTES,
                async {
                    let _ = sig_rx.await;
                },
                None,
            )
            .await
        });

        // Warm one runtime in the pool and keep `client_in` open.
        client_in
            .write_all(fixture.search_line(1).as_bytes())
            .await
            .expect("write");
        let mut first_reply = String::new();
        replies
            .read_line(&mut first_reply)
            .await
            .expect("first reply");

        sig_tx.send(()).expect("send shutdown signal");
        let exit = tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .expect("shutdown signal did not stop serve_stdio while stdin stayed open")
            .expect("server join");
        assert_eq!(exit, 0);
        assert_eq!(
            pool_check.closed_calls.load(Ordering::Acquire),
            1,
            "shutdown signal must call pool.close_all()"
        );
        assert!(pool_check.entries.lock().await.entries.is_empty());
        drop(client_in);
    }

    // Case 2: Stdout `BrokenPipe` while `stdin` stays open.
    {
        let (mut client_in, server_in) = tokio::io::duplex(64 * 1024);
        let pool = Arc::new(RuntimePool::new());
        let pool_check = Arc::clone(&pool);
        let server = tokio::spawn(async move {
            serve_stdio(
                server_in,
                BrokenPipeWriter,
                pool,
                MAX_STDIO_LINE_BYTES,
                MAX_QUEUED_BYTES,
                std::future::pending::<()>(),
                None,
            )
            .await
        });

        client_in
            .write_all(fixture.search_line(1).as_bytes())
            .await
            .expect("write to broken pipe server");
        client_in.flush().await.expect("flush");

        let exit = tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .expect("BrokenPipe on stdout left serve_stdio hung on open stdin")
            .expect("server join");
        assert_eq!(exit, 0);
        assert_eq!(
            pool_check.closed_calls.load(Ordering::Acquire),
            1,
            "BrokenPipe must call pool.close_all()"
        );
        assert!(pool_check.entries.lock().await.entries.is_empty());
        drop(client_in);
    }

    // Case 3 (Unix): Real `tokio::signal::unix::Signal` stream wakes `shutdown_signal`.
    #[cfg(unix)]
    {
        let sig = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::user_defined1())
            .expect("register SIGUSR1");
        let wait = tokio::spawn(shutdown_signal(Some(sig)));
        // `signal(...)` already installed Tokio's handler synchronously.
        // SAFETY: `raise` delivers `SIGUSR1` to this process after Tokio installed its handler.
        unsafe {
            libc::raise(libc::SIGUSR1);
        }
        tokio::time::timeout(Duration::from_secs(2), wait)
            .await
            .expect("shutdown_signal did not resolve on Unix signal")
            .expect("join");
    }
}

/// Byte-weighted backpressure (`max_queued_bytes`) must stop reading additional
/// stdin frames once in-flight queued frames reach the byte cap, then drain and
/// complete every remaining frame once earlier requests finish.
#[tokio::test]
async fn queued_frame_bytes_cap_applies_backpressure_and_recovers_to_zero() {
    let fixture = StdioFixture::new();
    let (mut client_in, server_in) = tokio::io::duplex(256 * 1024);
    let (server_out, client_out) = tokio::io::duplex(256 * 1024);
    let mut replies = BufReader::new(client_out);

    let gate = AdmitGate::new(true);
    let mut pool_inner = RuntimePool::new();
    pool_inner.admit_gate = Some(Arc::clone(&gate));
    let pool = Arc::new(pool_inner);

    let task_len = Arc::new(AtomicUsize::new(0));
    let task_len_obs = Arc::clone(&task_len);
    // Cap queued bytes at 2 KiB while sending 20 × ~1 KiB frames (~20 KiB total).
    let server = tokio::spawn(async move {
        serve_stdio(
            server_in,
            server_out,
            pool,
            16 * 1024,
            2048,
            std::future::pending::<()>(),
            Some(task_len_obs),
        )
        .await
    });

    let pad = "p".repeat(900);
    for id in 1..=20u64 {
        let mut line = json!({
            "id": id,
            "tool": "localSearch",
            "input": { "queries": [{ "matchString": ["alpha"], "path": ".", "exclude": [format!("never-{id}-{pad}")] }] },
            "root": fixture.root,
        })
        .to_string();
        line.push('\n');
        client_in.write_all(line.as_bytes()).await.expect("write");
    }
    client_in.flush().await.expect("flush");

    // Wait for the first tasks to enter `handle_request`, then give the read loop
    // several yields to ensure it stays gated well below all 20 frames.
    while gate.admitted.load(Ordering::Acquire) < 2 {
        let notified = gate.entered.notified();
        if gate.admitted.load(Ordering::Acquire) >= 2 {
            break;
        }
        tokio::time::timeout(Duration::from_secs(5), notified)
            .await
            .expect("first frames admitted");
    }
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    let held_tasks = task_len.load(Ordering::Acquire);
    assert!(
        held_tasks <= 4,
        "byte cap (2048 B) failed to stop reading ~1 KiB frames; queued tasks = {held_tasks}"
    );

    gate.hold.store(false, Ordering::Release);
    gate.release.notify_waiters();
    drop(client_in);

    let mut seen_ok = 0usize;
    loop {
        let mut line = String::new();
        let n = tokio::time::timeout(Duration::from_secs(10), replies.read_line(&mut line))
            .await
            .expect("did not hang")
            .expect("read");
        if n == 0 {
            break;
        }
        let reply: Value = serde_json::from_str(&line).expect("json");
        assert_eq!(reply["exit"], 0, "{reply}");
        seen_ok += 1;
    }
    assert_eq!(seen_ok, 20, "all 20 frames must drain after gate release");
    assert_eq!(server.await.expect("server"), 0);
    assert_eq!(task_len.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn canonical_root_keys_deduplicate_relative_and_symlink_roots_and_invalidate_on_config_edit()
{
    let fixture = StdioFixture::new();
    let parent = tempfile::tempdir().expect("parent");
    let link = parent.path().join("repo-link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&fixture.root, &link).expect("symlink");
    #[cfg(not(unix))]
    let link = fixture.root.clone();

    let mut pool = RuntimePool::new();
    pool.process_cwd = Some(fixture.root.clone());

    let lease_none = pool.lease_for(&None).await.expect("None root");
    let lease_dot = pool
        .lease_for(&Some(PathBuf::from(".")))
        .await
        .expect("dot root");
    let lease_link = pool
        .lease_for(&Some(link.clone()))
        .await
        .expect("symlink root");
    assert_eq!(
        pool.builds.load(Ordering::Acquire),
        1,
        "None, '.', and symlink to the same directory must share 1 runtime build"
    );
    drop((lease_none, lease_dot, lease_link));

    // Editing `.octocode/.octocoderc` with an identity-changing setting must
    // invalidate the cached entry, rebuild once, and cache the updated runtime.
    let rc_dir = fixture.root.join(".octocode");
    std::fs::create_dir_all(&rc_dir).expect("rc dir");
    std::fs::write(rc_dir.join(".octocoderc"), r#"{"lsp":{"prewarm":"off"}}"#).expect("write rc");
    let lease_rebuilt = pool.lease_for(&None).await.expect("rebuilt");
    let lease_reused = pool
        .lease_for(&Some(link))
        .await
        .expect("reused after rebuild");
    assert_eq!(
        pool.builds.load(Ordering::Acquire),
        2,
        "config file edit must rebuild once and cache the updated runtime"
    );
    drop((lease_rebuilt, lease_reused));
    pool.close_all().await;
}
