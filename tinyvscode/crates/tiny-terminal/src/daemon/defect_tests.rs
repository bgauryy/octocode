//! Regression tests for `--pty-daemon` process-lifecycle invariants: zero signals after reap,
//! `SIGHUP` -> `SIGKILL` escalation, live-listener socket preservation, and stale-socket recovery.

use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tiny_config::ipc::LocalStream;

use super::client::{kill_session, list_sessions, reap_orphaned_sessions, spawn_via_socket};
use super::in_process::InProcessDaemon;
use super::server::run_socket_probe_fixture;
use super::{SpawnSpec, socket_path};

fn scratch_home() -> tempfile::TempDir {
    let base =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-daemon-defects");
    let _ = std::fs::create_dir_all(&base);
    tempfile::TempDir::new_in(base).expect("tempdir")
}

fn sh_spec(cwd: &Path, script: &str) -> SpawnSpec {
    SpawnSpec {
        cwd: cwd.to_path_buf(),
        program: "/bin/sh".to_owned(),
        args: vec!["-c".to_owned(), script.to_owned()],
        env: Vec::new(),
        cols: 80,
        lines: 24,
        cell_width: 8,
        cell_height: 16,
    }
}

/// Whether a process with this id exists (signal `0` only checks).
fn alive(pid: u32) -> bool {
    Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Force-kills a process and its group when the test ends, pass or fail.
struct KillOnDrop(u32);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{}", self.0), &self.0.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    done()
}

/// Defect 1. Once a detached shell has exited and `finish_session` reaped its PTY, killing or
/// reconciling that session removes it from the daemon map without sending any OS signal to the
/// (now reusable) PID.
#[test]
fn exited_detached_session_is_reaped_without_signaling_recycled_pid() {
    let dir = scratch_home();
    let sock = socket_path(dir.path());
    let daemon = InProcessDaemon::start(sock.clone()).unwrap();

    let mut attached = spawn_via_socket(
        LocalStream::connect(&sock).unwrap(),
        &sh_spec(dir.path(), "sleep 0.1"),
    )
    .unwrap();
    let (id, pid) = (attached.id, attached.shell_pid);
    attached.writer.detach();
    drop(attached);

    let exited = wait_until(Duration::from_secs(5), || {
        list_sessions(dir.path())
            .iter()
            .any(|s| s.id == id && s.exited.is_some())
    });
    assert!(
        exited,
        "exited detached session remains inspectable until reaped"
    );
    assert!(
        wait_until(Duration::from_secs(2), || !alive(pid)),
        "shell {pid} must be reaped when its PTY closes"
    );
    assert_eq!(daemon.kill_signals(), 0);

    let reaped = reap_orphaned_sessions(dir.path(), &[id]);
    assert_eq!(reaped, vec![id]);
    assert_eq!(
        daemon.kill_signals(),
        0,
        "reaping an already-exited session must send 0 OS signals"
    );
    assert!(list_sessions(dir.path()).is_empty());
}

/// Defect 5. Closing a tab escalates from `SIGHUP` to `SIGKILL` after a short grace period so a
/// program ignoring `SIGHUP` cannot leak after its session leaves the daemon's list.
#[test]
fn kill_ends_a_shell_that_ignores_sighup() {
    let dir = scratch_home();
    let sock = socket_path(dir.path());
    let _daemon = InProcessDaemon::start(sock.clone()).unwrap();

    let attached = spawn_via_socket(
        LocalStream::connect(&sock).unwrap(),
        &sh_spec(dir.path(), "trap '' HUP; while :; do sleep 0.05; done"),
    )
    .unwrap();
    let (id, pid) = (attached.id, attached.shell_pid);
    let _cleanup = KillOnDrop(pid);
    std::thread::sleep(Duration::from_millis(150));

    kill_session(dir.path(), id);
    assert!(
        list_sessions(dir.path()).iter().all(|s| s.id != id),
        "the killed session left the list"
    );
    assert!(
        wait_until(Duration::from_secs(3), || !alive(pid)),
        "shell {pid} ignored SIGHUP and still runs after its session was killed"
    );
}

/// Defect 6. A daemon that finds a socket whose owner is listening (accepting connections) but
/// slow to answer must never unlink or replace that live owner's socket.
#[test]
fn a_listening_socket_that_does_not_answer_is_not_taken_over() {
    let dir = scratch_home();
    let sock = socket_path(dir.path());
    std::fs::create_dir_all(sock.parent().unwrap()).unwrap();
    let _owner = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let before = std::fs::metadata(&sock).unwrap().ino();

    let stop = AtomicBool::new(true);
    let res = run_socket_probe_fixture(dir.path(), &stop);
    assert!(
        res.is_err(),
        "second daemon must refuse to take over live socket"
    );

    let after = std::fs::metadata(&sock).map(|m| m.ino()).ok();
    assert_eq!(
        after,
        Some(before),
        "the second daemon removed or replaced the live owner's socket"
    );
}

/// Companion to Defect 6: a leftover socket file with no live listener (`ECONNREFUSED`) is still
/// cleaned up so a fresh daemon can bind.
#[test]
fn stale_refused_socket_is_cleaned_up_by_new_daemon() {
    let dir = scratch_home();
    let sock = socket_path(dir.path());
    std::fs::create_dir_all(sock.parent().unwrap()).unwrap();
    let stale_listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    drop(stale_listener);
    assert!(std::fs::symlink_metadata(&sock).is_ok());

    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let task = scope.spawn(|| run_socket_probe_fixture(dir.path(), &stop));
        let replaced = wait_until(Duration::from_secs(2), || {
            super::try_connect(dir.path()).is_some()
        });
        stop.store(true, Ordering::SeqCst);
        let _ = LocalStream::connect(&sock);
        task.join().unwrap().unwrap();
        assert!(replaced, "new daemon did not replace dead stale socket");
    });
}
