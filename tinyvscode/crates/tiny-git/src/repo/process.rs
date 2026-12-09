//! Running a built git command: process-group confinement, bounded wait, exit-code checks,
//! and concurrent pipe draining without deadlocks.

use std::ffi::OsStr;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use super::Repo;

/// Wall-clock deadline for local git commands (`status`, `diff`, `log`, `apply`, `worktree`).
pub const LOCAL_GIT_TIMEOUT: Duration = Duration::from_secs(30);
/// Wall-clock deadline for network git commands (`fetch`, `pull`, `push`).
pub const REMOTE_GIT_TIMEOUT: Duration = Duration::from_mins(2);
/// Hard ceiling on buffered `stdout` or `stderr` from a single git subprocess (`64 MiB`).
const MAX_GIT_STREAM_BYTES: usize = 64 << 20;
/// Maximum grace wait after git exits for any detached descendant still holding its pipe open.
const POST_EXIT_PIPE_DRAIN: Duration = Duration::from_millis(200);

impl Repo {
    /// Runs git and returns stdout; a nonzero exit is an error carrying stderr.
    pub(super) fn run<I, S>(&self, args: I) -> Result<Vec<u8>>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.run_allowing(args, &[0])
    }

    pub(super) fn run_allowing<I, S>(&self, args: I, ok_codes: &[i32]) -> Result<Vec<u8>>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut cmd = self.checked()?;
        cmd.args(args);
        let out = run_command_bounded(cmd, None, LOCAL_GIT_TIMEOUT)?;
        check(&out, ok_codes)?;
        Ok(out.stdout)
    }

    pub(super) fn run_with_stdin(&self, args: &[&str], input: &[u8]) -> Result<()> {
        let mut cmd = self.checked()?;
        cmd.args(args);
        let out = run_command_bounded(cmd, Some(input), LOCAL_GIT_TIMEOUT)?;
        check(&out, &[0])
    }
}

pub(super) fn with_paths<'a, P: AsRef<Path>>(
    args: &'a [&'a str],
    paths: &'a [P],
) -> Vec<&'a OsStr> {
    args.iter()
        .map(OsStr::new)
        .chain(paths.iter().map(|p| p.as_ref().as_os_str()))
        .collect()
}

/// Places `cmd` in a dedicated process group so timeouts terminate git and all spawned helpers.
pub(crate) fn own_group(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(0x0800_0200);
    }
}

/// Kills the process group rooted at `pid` so credential helpers, hooks, or filters cannot leak.
pub(crate) fn kill_group(pid: u32) {
    if pid <= 1 {
        return;
    }
    #[cfg(unix)]
    {
        let _ = Command::new("/bin/kill")
            .args(["-s", "KILL", "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        use std::path::PathBuf;
        let root = std::env::var_os("SystemRoot")
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        let _ = Command::new(root.join(r"System32\taskkill.exe"))
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn spawn_pipe_reader(
    mut pipe: impl Read + Send + 'static,
) -> (
    std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    std::sync::mpsc::Receiver<()>,
) {
    let acc = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let acc_bg = std::sync::Arc::clone(&acc);
    let (done_tx, done_rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut chunk = [0u8; 16 * 1024];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let mut guard = acc_bg
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let room = (MAX_GIT_STREAM_BYTES + 1).saturating_sub(guard.len());
                    guard.extend_from_slice(&chunk[..n.min(room)]);
                    if guard.len() > MAX_GIT_STREAM_BYTES {
                        break;
                    }
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = done_tx.send(());
    });
    (acc, done_rx)
}

fn take_pipe_bytes(buf: &std::sync::Mutex<Vec<u8>>) -> Vec<u8> {
    std::mem::take(
        &mut *buf
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

/// Spawns `cmd` in its own process group, feeds optional `input` concurrently with stdout/stderr
/// readers so OS pipe buffers cannot deadlock, and enforces `timeout` (killing the group on expiry).
pub(crate) fn run_command_bounded(
    mut cmd: Command,
    input: Option<&[u8]>,
    timeout: Duration,
) -> Result<Output> {
    own_group(&mut cmd);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    let mut child = cmd.spawn().context("could not run git")?;
    let pid = child.id();
    let stdout_pipe = child.stdout.take().context("missing git stdout")?;
    let stderr_pipe = child.stderr.take().context("missing git stderr")?;

    let writer = if let Some(bytes) = input {
        let mut stdin = child.stdin.take().context("git stdin was not piped")?;
        let payload = bytes.to_vec();
        Some(std::thread::spawn(move || stdin.write_all(&payload)))
    } else {
        None
    };

    let (out_buf, out_done) = spawn_pipe_reader(stdout_pipe);
    let (err_buf, err_done) = spawn_pipe_reader(stderr_pipe);

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait().context("could not wait for git")? {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                kill_group(pid);
                let _ = child.kill();
                let _ = child.wait();
                if let Some(w) = writer {
                    let _ = w.join();
                }
                let _ = out_done.recv_timeout(POST_EXIT_PIPE_DRAIN);
                let _ = err_done.recv_timeout(POST_EXIT_PIPE_DRAIN);
                bail!("git command timed out after {}s", timeout.as_secs().max(1));
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };

    let _ = out_done.recv_timeout(POST_EXIT_PIPE_DRAIN);
    let _ = err_done.recv_timeout(POST_EXIT_PIPE_DRAIN);
    let stdout = take_pipe_bytes(&out_buf);
    let stderr = take_pipe_bytes(&err_buf);
    if stdout.len() > MAX_GIT_STREAM_BYTES || stderr.len() > MAX_GIT_STREAM_BYTES {
        kill_group(pid);
        bail!(
            "git command output exceeded {} MiB limit",
            MAX_GIT_STREAM_BYTES >> 20
        );
    }

    if let Some(w) = writer {
        match w.join() {
            Ok(Ok(())) => {}
            Ok(Err(err)) if err.kind() == ErrorKind::BrokenPipe && !status.success() => {}
            Ok(Err(err)) => return Err(err).context("could not send input to git"),
            Err(_) => bail!("git input writer panicked"),
        }
    }

    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// Accepts an exit code in `ok_codes`; any other exit is an error carrying git's message.
pub(super) fn check(out: &Output, ok_codes: &[i32]) -> Result<()> {
    match out.status.code() {
        Some(code) if ok_codes.contains(&code) => Ok(()),
        _ => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            let message = if stderr.trim().is_empty() {
                stdout
            } else {
                stderr
            };
            bail!("{}", message.trim())
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn test_scratch_dir() -> tempfile::TempDir {
        let base =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-git-tests");
        let _ = std::fs::create_dir_all(&base);
        tempfile::TempDir::new_in(base).expect("tempdir")
    }

    #[test]
    fn concurrent_pipe_does_not_deadlock_when_both_pipes_fill() {
        let mut cmd = Command::new("sh");
        cmd.args([
            "-c",
            "dd if=/dev/zero bs=1024 count=256 >&2 2>/dev/null; wc -c",
        ]);
        let payload = vec![b'x'; 256 * 1024];
        let out =
            run_command_bounded(cmd, Some(&payload), Duration::from_secs(10)).expect("bounded");
        assert!(out.status.success());
        assert_eq!(out.stderr.len(), 256 * 1024);
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            (256 * 1024).to_string()
        );
    }

    #[test]
    fn timeout_kills_entire_process_group_including_grandchildren() {
        let scratch = test_scratch_dir();
        let pid_file = scratch.path().join("grandchild.pid");
        let mut cmd = Command::new("sh");
        cmd.args([
            "-c",
            &format!(
                "sh -c 'sleep 60' & echo $! > \"{}\"; sleep 60",
                pid_file.display()
            ),
        ]);
        let Err(err) = run_command_bounded(cmd, None, Duration::from_millis(150)) else {
            panic!("expected git command timeout");
        };
        assert!(err.to_string().contains("timed out"), "{err}");

        let raw_pid = std::fs::read_to_string(&pid_file).expect("read pid file");
        let grandchild_pid: u32 = raw_pid.trim().parse().expect("parse pid");
        // Poll briefly for OS reap / group termination.
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let alive = Command::new("/bin/kill")
                .args(["-0", &grandchild_pid.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !alive {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("grandchild PID {grandchild_pid} leaked after git timeout");
    }

    #[test]
    fn detached_descendant_holding_stdout_does_not_hang_after_child_exits() {
        let scratch = test_scratch_dir();
        let pid_file = scratch.path().join("bg.pid");
        let mut cmd = Command::new("sh");
        cmd.args([
            "-c",
            &format!(
                "python3 -c 'import os, subprocess, sys; p = subprocess.Popen([\"sleep\", \"8\"], start_new_session=True); open(sys.argv[1], \"w\").write(str(p.pid)); print(\"done-fast\")' \"{}\"",
                pid_file.display()
            ),
        ]);
        let t0 = Instant::now();
        let out = run_command_bounded(cmd, None, Duration::from_secs(10)).expect("bounded");
        let elapsed = t0.elapsed();
        if let Ok(raw) = std::fs::read_to_string(&pid_file)
            && let Ok(bg_pid) = raw.trim().parse::<u32>()
        {
            let _ = Command::new("/bin/kill")
                .args(["-KILL", &bg_pid.to_string()])
                .status();
        }
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "done-fast");
        assert!(
            elapsed < Duration::from_secs(3),
            "post-exit pipe drain hung for {elapsed:?} waiting on detached child"
        );
    }
}
