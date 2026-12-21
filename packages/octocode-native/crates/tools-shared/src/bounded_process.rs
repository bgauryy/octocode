//! A bounded helper subprocess: optional stdin, capped stdout, a wall-clock limit,
//! cooperative cancellation, and (on Unix) its own process group so a
//! timeout or cancel also kills any grandchildren it started.
//!
//! A descendant that left the group (`setsid`) and kept the output pipes open
//! cannot be found by a tree walk once its parent is gone. It never holds the
//! call: after the command ends, reads drain what is pending, stop at the next
//! quiet moment and drop the pipes (see [`gated::Gated`]).
use octocode_runtime_base::execution::cancel::CancellationCheck;
use std::{
    process::{Command, ExitStatus, Stdio},
    sync::{Arc, OnceLock},
    thread,
    time::{Duration, Instant},
};

mod capture;
mod gated;

use capture::{read_capped, read_chunks, read_nul_records, read_stderr};
use gated::Gated;

/// Why a bounded run produced no output. The message names the command.
#[derive(Debug, Eq, PartialEq)]
pub enum BoundedError {
    /// The cancellation check fired, before the spawn or while waiting.
    Cancelled(String),
    /// The wall-clock limit passed; the process group was killed.
    TimedOut(String),
    /// The command could not start or be reaped, or overflowed its output.
    Failed(String),
}

/// A read of a command's output pipe that failed: an I/O error, a record over
/// its cap, an unterminated record, or the caller's sink refusing a piece.
/// The text joins the run's label in [`BoundedError::Failed`].
#[derive(Debug, Eq, PartialEq)]
pub struct ReadError(String);

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ReadError {}

impl From<String> for ReadError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for ReadError {
    fn from(message: &str) -> Self {
        Self(message.to_owned())
    }
}

impl From<std::io::Error> for ReadError {
    fn from(error: std::io::Error) -> Self {
        Self(error.to_string())
    }
}

impl From<BoundedError> for String {
    fn from(error: BoundedError) -> Self {
        match error {
            BoundedError::Cancelled(message)
            | BoundedError::TimedOut(message)
            | BoundedError::Failed(message) => message,
        }
    }
}

pub struct BoundedOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    /// The first [`STDERR_BYTES`] of stderr, for an error message. When
    /// stderr was cut short, a closing `[stderr …]` line says so (see
    /// `capture::with_cut_note`), so any message that quotes it carries the note.
    pub stderr: Vec<u8>,
}

const STDERR_BYTES: usize = 64 * 1024;
/// The longest wait between checks that the command ended. The wait starts at
/// `POLL / POLL_FIRST_DIVISOR`, so a command that ends at once is not held for a full
/// interval, and doubles up to this while a long command runs.
const POLL: Duration = Duration::from_millis(20);
const POLL_FIRST_DIVISOR: u32 = 20;

/// The first wait between checks.
fn first_pause() -> Duration {
    POLL / POLL_FIRST_DIVISOR
}

/// The wait after `pause`: doubled, never past [`POLL`].
fn next_pause(pause: Duration) -> Duration {
    (pause * 2).min(POLL)
}

/// Runs `command` to completion. `label` names it in errors.
pub fn run_bounded(
    command: Command,
    label: &str,
    timeout: Duration,
    max_stdout: usize,
    cancel: &dyn CancellationCheck,
) -> Result<BoundedOutput, BoundedError> {
    run_bounded_input(command, label, timeout, max_stdout, None, cancel)
}

/// [`run_bounded`] feeding `input` to the command's stdin, then closing it.
pub fn run_bounded_input(
    command: Command,
    label: &str,
    timeout: Duration,
    max_stdout: usize,
    input: Option<&[u8]>,
    cancel: &dyn CancellationCheck,
) -> Result<BoundedOutput, BoundedError> {
    run_bounded_draining(
        command,
        label,
        timeout,
        max_stdout,
        input,
        DRAIN_GRACE,
        cancel,
    )
}

/// [`run_bounded`] with stderr's drain grace named, so a test can end stderr
/// at once while stdout keeps [`DRAIN_GRACE`].
fn run_bounded_draining(
    command: Command,
    label: &str,
    timeout: Duration,
    max_stdout: usize,
    input: Option<&[u8]>,
    stderr_grace: Duration,
    cancel: &dyn CancellationCheck,
) -> Result<BoundedOutput, BoundedError> {
    let (status, (stdout, exceeded), stderr) = run_bounded_with_stdout(
        command,
        label,
        timeout,
        input,
        stderr_grace,
        cancel,
        move |stdout| read_capped(stdout, max_stdout),
    )?;
    if exceeded {
        return Err(BoundedError::Failed(format!(
            "{label} exceeded the {} MiB output limit",
            max_stdout / (1024 * 1024)
        )));
    }
    Ok(BoundedOutput {
        status,
        stdout,
        stderr,
    })
}

fn run_bounded_with_stdout<T: Send, F>(
    mut command: Command,
    label: &str,
    timeout: Duration,
    input: Option<&[u8]>,
    stderr_grace: Duration,
    cancel: &dyn CancellationCheck,
    reader: F,
) -> Result<(ExitStatus, T, Vec<u8>), BoundedError>
where
    F: FnOnce(Option<Gated<std::process::ChildStdout>>) -> Result<T, ReadError> + Send,
{
    cancel.check().map_err(BoundedError::Cancelled)?;
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    octocode_engine::process::contain(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| BoundedError::Failed(format!("cannot run {label}: {error}")))?;
    let mut tree = match octocode_engine::process::Job::attach(&child, None) {
        Ok(tree) => tree,
        Err(message) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(BoundedError::Failed(format!(
                "cannot contain {label}: {message}"
            )));
        }
    };
    // Set once the command has ended: readers then drain what is pending and stop.
    let finished: Arc<OnceLock<Instant>> = Arc::new(OnceLock::new());
    let stdout = child
        .stdout
        .take()
        .map(|pipe| Gated::new(pipe, Arc::clone(&finished), DRAIN_GRACE));
    let stderr = child
        .stderr
        .take()
        .map(|pipe| Gated::new(pipe, Arc::clone(&finished), stderr_grace));
    let stdin = child.stdin.take();
    let started = Instant::now();
    let (outcome, status, stdout, stderr) = thread::scope(|scope| {
        // Written from its own thread: a command that fills its stdout pipe
        // before it has read all its input must not deadlock with this write.
        // A command that ends early breaks the pipe, which ends the write.
        scope.spawn(move || {
            if let (Some(mut pipe), Some(input)) = (stdin, input) {
                let _ = std::io::Write::write_all(&mut pipe, input);
            }
        });
        let stdout_reader = scope.spawn(|| reader(stdout));
        let stderr_reader = scope.spawn(|| read_stderr(stderr));
        let mut pause = first_pause();
        let outcome = loop {
            #[cfg(unix)]
            let completed = octocode_engine::process::exited_without_reaping(child.id());
            #[cfg(not(unix))]
            let completed = child.try_wait().map(|status| status.is_some());
            match completed {
                Ok(true) => break Ok(()),
                Err(error) => {
                    break Err(BoundedError::Failed(format!(
                        "{label} could not be reaped: {error}"
                    )));
                }
                Ok(false) => {}
            }
            if let Err(reason) = cancel.check() {
                break Err(BoundedError::Cancelled(reason));
            }
            if started.elapsed() >= timeout {
                break Err(BoundedError::TimedOut(format!(
                    "{label} timed out after {}s",
                    timeout.as_secs_f64()
                )));
            }
            thread::sleep(pause);
            pause = next_pause(pause);
        };
        // Sweep while the leader is still unreaped: its pid cannot be reused.
        octocode_engine::process::kill_tree(child.id());
        tree.terminate();
        let _ = child.kill();
        let status = child.wait();
        let _ = finished.set(Instant::now());
        let reader_failed =
            |stream: &str| BoundedError::Failed(format!("{label} {stream} reader failed"));
        let stdout = stdout_reader
            .join()
            .map_err(|_| reader_failed("output"))
            .and_then(|value| {
                value.map_err(|message| BoundedError::Failed(format!("{label}: {message}")))
            });
        let stderr = stderr_reader.join().map_err(|_| reader_failed("error"));
        (outcome, status, stdout, stderr)
    });
    outcome?;
    let status = status
        .map_err(|error| BoundedError::Failed(format!("{label} could not be reaped: {error}")))?;
    Ok((status, stdout?, stderr?))
}

/// Runs `command` while delivering NUL-delimited stdout records to `record`.
///
/// The record cap deliberately reuses the caller's collected-output cap: a
/// malformed individual record remains bounded, while a legitimate index with
/// many records is not rejected for its aggregate size.
pub fn run_bounded_records(
    command: Command,
    label: &str,
    timeout: Duration,
    max_record: usize,
    cancel: &dyn CancellationCheck,
    record: &mut (dyn FnMut(&[u8]) -> Result<(), ReadError> + Send),
) -> Result<BoundedOutput, BoundedError> {
    let (status, (), stderr) = run_bounded_with_stdout(
        command,
        label,
        timeout,
        None,
        DRAIN_GRACE,
        cancel,
        move |stdout| read_nul_records(stdout, max_record, record),
    )?;
    Ok(BoundedOutput {
        status,
        stdout: Vec::new(),
        stderr,
    })
}

/// Runs `command` with `input` on stdin, delivering its stdout to `chunk` as
/// it arrives and keeping none of it: output of any size passes through in
/// bounded pieces. The sink's error fails the run.
pub fn run_bounded_chunks(
    command: Command,
    label: &str,
    timeout: Duration,
    input: Option<&[u8]>,
    cancel: &dyn CancellationCheck,
    chunk: &mut (dyn FnMut(&[u8]) -> Result<(), ReadError> + Send),
) -> Result<BoundedOutput, BoundedError> {
    let (status, (), stderr) = run_bounded_with_stdout(
        command,
        label,
        timeout,
        input,
        DRAIN_GRACE,
        cancel,
        move |stdout| read_chunks(stdout, chunk),
    )?;
    Ok(BoundedOutput {
        status,
        stdout: Vec::new(),
        stderr,
    })
}

/// How long readers may keep draining after the command ended. Only bytes the
/// command already wrote (at most one pipe buffer) are pending by then; a
/// detached descendant that keeps writing past this bound fails a read. That
/// fails the command when it is stdout; stderr ends there and says so (see
/// `capture::with_cut_note`).
const DRAIN_GRACE: Duration = Duration::from_secs(1);

#[cfg(all(test, unix))]
#[expect(
    clippy::expect_used,
    reason = "test module: clippy's allow-expect-in-tests does not see `cfg(all(test, unix))`"
)]
mod tests;

/// A detached descendant that keeps the output pipes open must not hold the
/// call (the fixture is described in `process_fixture`).
#[cfg(test)]
mod held_pipe_tests;

#[cfg(test)]
mod record_tests;
