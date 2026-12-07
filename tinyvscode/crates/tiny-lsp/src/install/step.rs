//! Running one program of an install: its own process group, output read as lines, the
//! cancel flag honoured, and progress while a download grows.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Instant;

use super::job::Job;
use super::{AFTER_EXIT, Event, Failure, MAX_RAW_LINE_BYTES, MAX_STEP_LINES, TAIL_LINES, fail};
use crate::detect::which;
use crate::process::{POLL, own_group};

/// What a step runs.
pub(super) struct Step<'a> {
    pub(super) tool: &'a str,
    args: Vec<OsString>,
    pub(super) env: Vec<(String, String)>,
    /// Send each output line as an event (otherwise only collect them).
    pub(super) echo: bool,
    /// Standard output goes to this file instead of lines.
    pub(super) stdout_to: Option<PathBuf>,
    /// Report this file's size against the total while the step runs.
    pub(super) watch: Option<(PathBuf, Option<u64>)>,
}

impl<'a> Step<'a> {
    pub(super) fn new(tool: &'a str, args: impl IntoIterator<Item = impl Into<OsString>>) -> Self {
        Self {
            tool,
            args: args.into_iter().map(Into::into).collect(),
            env: Vec::new(),
            echo: true,
            stdout_to: None,
            watch: None,
        }
    }
}

impl Job {
    /// Runs one program to its end and returns the lines it wrote (standard output and error,
    /// interleaved as they came).
    pub(super) fn step(&mut self, step: &Step<'_>) -> Result<Vec<String>, Failure> {
        let mut child = self.spawn(step)?;
        let lines = read_output(&mut child);
        let (output, status) = self.follow(step, &mut child, &lines)?;
        if status.is_none() {
            if let Ok(mut state) = self.control.state.lock() {
                state.pid = None;
            }
            crate::process::stop(&mut child);
        }
        if self.cancelled() {
            return Err(cancelled());
        }
        outcome(step, output.into(), status)
    }

    /// Starts the step's program in its own group, unless the install is cancelled; its pid
    /// is recorded under the same lock, so a cancel always reaches it.
    fn spawn(&self, step: &Step<'_>) -> Result<Child, Failure> {
        let program = which(step.tool, &self.installer.search_path)
            .ok_or_else(|| fail(format!("`{}` is not installed", step.tool)))?;
        let mut command = Command::new(&program);
        command
            .args(&step.args)
            .current_dir(&self.home)
            .env("PATH", &self.installer.search_path)
            .env("NO_COLOR", "1")
            .envs(step.env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null())
            .stderr(Stdio::piped());
        match &step.stdout_to {
            Some(path) => {
                let file = std::fs::File::create(path)
                    .map_err(|err| fail(format!("could not write {}: {err}", path.display())))?;
                command.stdout(file);
            }
            None => {
                command.stdout(Stdio::piped());
            }
        }
        own_group(&mut command);
        let mut state = self
            .control
            .state
            .lock()
            .map_err(|_| fail("the install's state is not usable"))?;
        if state.cancelled {
            return Err(cancelled());
        }
        let child = command
            .spawn()
            .map_err(|err| fail(format!("could not run {}: {err}", program.display())))?;
        state.pid = Some(child.id());
        Ok(child)
    }

    /// Collects the step's lines (the last [`MAX_STEP_LINES`]) until the program has exited
    /// and its output closed, or [`AFTER_EXIT`] after its exit; reports a watched file's
    /// growth meanwhile. The exit status is `None` when the output ended first.
    fn follow(
        &mut self,
        step: &Step<'_>,
        child: &mut Child,
        lines: &Receiver<String>,
    ) -> Result<(VecDeque<String>, Option<ExitStatus>), Failure> {
        let mut output: VecDeque<String> = VecDeque::new();
        let mut status: Option<ExitStatus> = None;
        let mut exited_at: Option<Instant> = None;
        let mut reported = None;
        loop {
            match lines.recv_timeout(POLL * 5) {
                Ok(line) => {
                    if step.echo {
                        self.line(line.clone());
                    }
                    if output.len() == MAX_STEP_LINES {
                        output.pop_front();
                    }
                    output.push_back(line);
                }
                Err(RecvTimeoutError::Disconnected) if status.is_some() => break,
                Err(RecvTimeoutError::Disconnected) => std::thread::sleep(POLL),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if let Some((file, total)) = &step.watch {
                let done = std::fs::metadata(file).map_or(0, |meta| meta.len());
                if reported != Some(done) {
                    reported = Some(done);
                    self.emit(Event::Progress {
                        done,
                        total: *total,
                    });
                }
            }
            if status.is_none() {
                let mut state = self
                    .control
                    .state
                    .lock()
                    .map_err(|_| fail("the install's state is not usable"))?;
                if let Ok(Some(exit)) = child.try_wait() {
                    state.pid = None;
                    status = Some(exit);
                    exited_at = Some(Instant::now());
                }
            } else if exited_at.is_some_and(|at| at.elapsed() > AFTER_EXIT) {
                break;
            }
        }
        Ok((output, status))
    }
}

/// Reads the child's standard output and error on their own threads, as lines.
fn read_output(child: &mut Child) -> Receiver<String> {
    let (sent, lines) = channel();
    for stream in [
        child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let sent = sent.clone();
        std::thread::spawn(move || read_lines(stream, &sent));
    }
    lines
}

/// The step's result from its exit status: its lines, or a failure with the last of them.
fn outcome(
    step: &Step<'_>,
    output: Vec<String>,
    status: Option<ExitStatus>,
) -> Result<Vec<String>, Failure> {
    match status {
        Some(status) if status.success() => Ok(output),
        Some(status) => Err(Failure {
            message: format!("`{}` failed ({status})", step.tool),
            last_lines: output
                .iter()
                .rev()
                .take(TAIL_LINES)
                .rev()
                .cloned()
                .collect(),
            cancelled: false,
        }),
        None => Err(fail(format!("`{}` did not finish", step.tool))),
    }
}

fn cancelled() -> Failure {
    Failure {
        message: "the install was cancelled".to_owned(),
        last_lines: Vec::new(),
        cancelled: true,
    }
}

/// Splits a stream into lines at `\n` or `\r` (progress bars redraw with `\r`), drops empty
/// ones and ANSI escapes.
fn read_lines(mut stream: impl Read, sent: &Sender<String>) {
    let mut pending = Vec::new();
    let mut buffer = [0u8; 8192];
    let flush = |pending: &mut Vec<u8>| {
        let line = strip_ansi(&String::from_utf8_lossy(pending));
        pending.clear();
        let line = line.trim_end();
        if !line.trim().is_empty() {
            let _ = sent.send(line.to_owned());
        }
    };
    loop {
        let read = match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        for &byte in &buffer[..read] {
            if byte == b'\n' || byte == b'\r' {
                flush(&mut pending);
            } else {
                pending.push(byte);
                if pending.len() >= MAX_RAW_LINE_BYTES {
                    flush(&mut pending);
                }
            }
        }
    }
    flush(&mut pending);
}

/// The text without ANSI control sequences (`ESC [ … letter`, `ESC ] … BEL`).
pub(super) fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}
