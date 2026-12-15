//! Spawning, graceful exit, and teardown of the server process tree.

use super::*;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::client::server_process::cleanup_failed_start;
use crate::client::server_process::lsp_spawn_program;
#[cfg(unix)]
use crate::client::server_process::{end_child, wait_for_graceful_exit};
#[cfg(unix)]
use tokio::time::timeout;

#[test]
fn node_shebang_launch_uses_node_instead_of_native_host() {
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let tmp = TmpDir::new();
        let script = tmp.0.join("octocode-engine-node-shebang");
        std::fs::write(
            &script,
            "#!/usr/bin/env node\nprocess.stdout.write(JSON.stringify(process.argv.slice(2)))\n",
        )
        .unwrap();
        let mut args = vec!["--stdio".to_owned(), "argument with spaces".to_owned()];
        let program = lsp_spawn_program(
            &script.to_string_lossy(),
            &mut args,
            &std::collections::HashMap::from([(
                "PATH".to_owned(),
                std::env::var("PATH").unwrap_or_default(),
            )]),
        )
        .await
        .unwrap();
        let output = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::process::Command::new(program)
                .args(args)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .unwrap()
        .unwrap();
        std::fs::remove_file(script).unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            r#"["--stdio","argument with spaces"]"#
        );
    });
}

// `sh` is used to spawn a real, minimal child process for the two tests
// below rather than a synthetic stand-in — the property under test
// (`wait_for_graceful_exit` actually observing/killing a real OS process) is
// not meaningfully testable without one. Gated to unix: this crate's CI runs
// `cargo test` only on its native host (macOS/Linux); the win32 platforms are
// cross-compiled release targets that are never executed in CI, and `sh` is
// not guaranteed on a developer's native Windows machine.
#[cfg(unix)]
#[test]
fn wait_for_graceful_exit_does_not_kill_a_promptly_exiting_process() {
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    runtime.block_on(async {
        let mut child = tokio::process::Command::new("sh")
            .args(["-c", "exit 0"])
            .kill_on_drop(true)
            .spawn()
            .expect("spawn sh");

        let exited_on_own = wait_for_graceful_exit(
            &mut child,
            tokio::time::Duration::from_millis(2_000),
            octocode_engine::process::TreeSnapshot::default(),
        )
        .await;

        assert!(
            exited_on_own,
            "expected the process to exit on its own within the bound, not be killed"
        );
    });
}

#[cfg(unix)]
#[test]
fn wait_for_graceful_exit_kills_a_process_that_ignores_the_window() {
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    runtime.block_on(async {
        let mut child = tokio::process::Command::new("sh")
            .args(["-c", "sleep 30"])
            .kill_on_drop(true)
            .spawn()
            .expect("spawn sh");

        let exited_on_own = wait_for_graceful_exit(
            &mut child,
            tokio::time::Duration::from_millis(50),
            octocode_engine::process::TreeSnapshot::default(),
        )
        .await;

        assert!(
            !exited_on_own,
            "expected escalation to kill for a process that outlives the graceful window"
        );
        // Confirm the process was actually terminated, not just abandoned —
        // it must be reapable promptly after the kill.
        let status = tokio::time::timeout(std::time::Duration::from_secs(2), child.wait())
            .await
            .expect("process should be reaped promptly after kill")
            .expect("wait should succeed");
        assert!(!status.success());
    });
}

/// The sweep signals `-pid`. Once the leader is reaped its pid can be
/// recycled, and a new process that leads its own group would take the
/// signal. The sweep must therefore fire while the leader is still
/// unreaped (alive or a zombie), on both the clean-exit and timeout paths.
#[cfg(unix)]
#[test]
fn group_sweep_fires_before_the_leader_is_reaped() {
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    runtime.block_on(async {
        for (script, window, expect_exit) in [("exit 0", 2_000, true), ("sleep 30", 50, false)] {
            let mut child = tokio::process::Command::new("sh")
                .args(["-c", script])
                .process_group(0)
                .kill_on_drop(true)
                .spawn()
                .expect("spawn sh");
            let reserved = std::cell::Cell::new(None);
            let exited = end_child(
                &mut child,
                tokio::time::Duration::from_millis(window),
                |pid| {
                    // SAFETY: signal 0 only checks that `pid` still names a
                    // process (a zombie counts); nothing is delivered.
                    let probe = unsafe { libc::kill(pid as i32, 0) };
                    reserved.set(Some(probe == 0));
                    std::future::ready(())
                },
            )
            .await;
            assert_eq!(exited, expect_exit, "{script}");
            assert_eq!(
                reserved.get(),
                Some(true),
                "{script}: the sweep ran after the leader was reaped"
            );
            assert!(
                child.id().is_none(),
                "{script}: the leader is reaped afterwards"
            );
        }
    });
}

#[cfg(unix)]
fn wait_until_gone(pid: i32) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    // SAFETY: signal 0 only checks whether the pid exists.
    while unsafe { libc::kill(pid, 0) } == 0 {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// `stop` overlapping a slow `start` neither deadlocks nor leaves the
/// server `start` publishes running with a live connection: it waits for the
/// start (same lock order) and then tears it down.
#[cfg(unix)]
#[test]
fn stop_overlapping_a_slow_start_waits_then_tears_it_down() {
    if !node_available() {
        return;
    }
    let tmp = TmpDir::new();
    let pid_file = tmp.0.join("octocode-engine-start-stop-pid");
    let (_tmp, root, config) = configurable_server(
        "octocode-engine-start-stop",
        &[
            ("FAKE_INIT_DELAY_MS", "600".into()),
            ("FAKE_PID_FILE", pid_file.to_string_lossy().into_owned()),
        ],
        None,
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let client = NativeLspClient::new(config);
        let starter = client.clone();
        let start = tokio::spawn(async move { starter.start().await });
        // The server writes its pid on spawn and answers `initialize` only
        // after FAKE_INIT_DELAY_MS: once the pid exists, start is in flight.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !pid_file.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "the slow server never spawned"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(!start.is_finished(), "start must still be in flight");
        timeout(Duration::from_secs(20), client.stop())
            .await
            .expect("stop must not deadlock against an in-flight start")
            .expect("stop");
        timeout(Duration::from_secs(20), start)
            .await
            .expect("start finishes")
            .expect("start task")
            .expect("start succeeds");
        assert!(
            client.connection_handle().await.is_err(),
            "stop must tear down the connection the overlapping start published"
        );
        assert!(client.inner.child.lock().await.is_none(), "child reaped");
        assert!(!client.is_alive().await);
    });
    let pid: i32 = std::fs::read_to_string(&pid_file)
        .expect("server pid")
        .trim()
        .parse()
        .expect("numeric pid");
    assert!(wait_until_gone(pid), "the started server was left running");
    let _ = std::fs::remove_file(pid_file);
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test]
async fn hard_kill_reaps_a_setsid_grandchild() {
    let dir = tempfile::tempdir().expect("dir");
    let pidfile = dir.path().join("escaped.pid");
    // Publish only after the complete pid is written and closed, so existence
    // cannot expose a created-but-empty file to the waiter.
    let mut child = tokio::process::Command::new("python3")
        .args(["-c", "import os,sys,time\nif os.fork()==0:\n os.setsid()\n p=sys.argv[1]\n with open(p+'.tmp','w') as f:\n  f.write(str(os.getpid()))\n os.rename(p+'.tmp',p)\n time.sleep(60)\nelse:\n time.sleep(60)\n"])
        .arg(&pidfile).process_group(0).kill_on_drop(true).spawn().expect("python3");
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !pidfile.exists() && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let pid: i32 = std::fs::read_to_string(pidfile)
        .expect("escaped pid")
        .trim()
        .parse()
        .unwrap();
    cleanup_failed_start(&mut child, None, None).await;
    assert!(child.id().is_none(), "the direct child must also be reaped");
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    // SAFETY: signal 0 only probes the fixture child's existence.
    while unsafe { libc::kill(pid, 0) } == 0 && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // SAFETY: signal 0 only probes the fixture child's existence.
    let survived = unsafe { libc::kill(pid, 0) } == 0;
    if survived {
        // SAFETY: the fixture recorded this live child's pid.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }
    assert!(!survived, "setsid grandchild {pid} survived hard kill");
}

/// A server that exits promptly on `exit` re-parents a descendant that left
/// its session (jdtls's Gradle daemon): no walk after the exit finds it, so
/// `stop` must read the tree first and end it too.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn stop_ends_a_detached_daemon_after_a_graceful_exit() {
    if !node_available() {
        return;
    }
    let tmp = TmpDir::new();
    let daemon_file = tmp.0.join("octocode-engine-daemon-pid");
    let (_tmp, root, config) = configurable_server(
        "octocode-engine-stop-daemon",
        &[(
            "FAKE_DAEMON_PID_FILE",
            daemon_file.to_string_lossy().into_owned(),
        )],
        None,
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let daemon: i32 = runtime.block_on(async {
        let client = NativeLspClient::new(config);
        client.start().await.expect("start");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !daemon_file.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "the daemon never started"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let daemon = std::fs::read_to_string(&daemon_file)
            .expect("daemon pid")
            .trim()
            .parse()
            .expect("numeric pid");
        timeout(Duration::from_secs(20), client.stop())
            .await
            .expect("stop")
            .expect("stop");
        daemon
    });
    let gone = wait_until_gone(daemon);
    if !gone {
        // SAFETY: the fixture recorded this daemon's pid; end it so the
        // failure leaves nothing behind.
        unsafe {
            libc::kill(daemon, libc::SIGKILL);
        }
    }
    let _ = std::fs::remove_dir_all(root);
    assert!(
        gone,
        "the detached daemon {daemon} outlived the server's stop"
    );
}

#[cfg(unix)]
#[test]
fn server_command_spawns_isolated_process_group_surviving_spawning_thread_exit() {
    if !node_available() {
        return;
    }
    let (_tmp, root, config) = configurable_server("octocode-engine-long-lived-spawn", &[], None);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    // Spawn `server_command` on a dedicated OS thread that exits immediately,
    // keeping its stdin pipe open on the caller thread so only a thread-bound
    // `PR_SET_PDEATHSIG` could kill the server.
    let (mut child, _stdin) = std::thread::spawn({
        let config = config.clone();
        move || {
            let thread_rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("spawning thread runtime");
            thread_rt.block_on(async move {
                let mut command = crate::client::lifecycle::server_command(
                    &config,
                    None,
                    crate::client::server_process::Launch::Asked,
                )
                .await
                .expect("server_command");
                let mut child = command.spawn().expect("spawn server");
                let stdin = child.stdin.take().expect("piped stdin");
                (child, stdin)
            })
        }
    })
    .join()
    .expect("spawning OS thread joins");

    std::thread::sleep(Duration::from_millis(100));

    let pid = child.id().expect("live child pid");
    let raw_pid = libc::pid_t::try_from(pid).expect("pid fits pid_t");
    // SAFETY: `getpgid` reads `raw_pid`'s process group without side effects.
    let pgid = unsafe { libc::getpgid(raw_pid) };
    assert_eq!(
        pgid, raw_pid,
        "server_command must place the pooled server in its own process group"
    );
    assert!(
        child.try_wait().expect("try_wait").is_none(),
        "pooled LSP server must survive exit of the OS thread that spawned it"
    );

    runtime.block_on(async {
        octocode_engine::process::kill_tree(pid);
        let _ = child.wait().await;
    });
    assert!(wait_until_gone(raw_pid), "server process must be reaped");
    let _ = std::fs::remove_dir_all(root);
}
