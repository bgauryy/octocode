//! Running a built git command: exit-code checks and stdin piping without deadlocks.

use std::ffi::OsStr;
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::{Child, Output, Stdio};

use anyhow::{Context, Result, bail};

use super::Repo;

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
        let out = self
            .checked()?
            .args(args)
            .output()
            .context("could not run git")?;
        check(&out, ok_codes)?;
        Ok(out.stdout)
    }

    pub(super) fn run_with_stdin(&self, args: &[&str], input: &[u8]) -> Result<()> {
        let child = self
            .checked()?
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("could not run git")?;
        let out = pipe_input(child, input)?;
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

/// Feeds `input` to `child`'s stdin while concurrently draining its stdout and stderr, so
/// neither side can deadlock on a full OS pipe buffer.
fn pipe_input(mut child: Child, input: &[u8]) -> Result<Output> {
    let mut stdin = child.stdin.take().context("git stdin was not piped")?;
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(input));
        let out = child.wait_with_output().context("could not wait for git")?;
        match writer.join() {
            Ok(Ok(())) => Ok(out),
            // If git exited early with an error before reading all of stdin, surface git's
            // own stderr through `check` rather than masking it with BrokenPipe.
            Ok(Err(err)) if err.kind() == ErrorKind::BrokenPipe && !out.status.success() => Ok(out),
            Ok(Err(err)) => Err(err).context("could not send input to git"),
            Err(_) => bail!("git input writer panicked"),
        }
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
    use std::process::Command;

    use super::*;

    #[test]
    fn concurrent_pipe_does_not_deadlock_when_both_pipes_fill() {
        // The child writes 256 KiB to stderr BEFORE reading stdin, while the parent writes
        // 256 KiB to stdin. Sequential write_all -> wait_with_output deadlocks on 64 KiB OS pipes.
        let child = Command::new("sh")
            .args([
                "-c",
                "dd if=/dev/zero bs=1024 count=256 >&2 2>/dev/null; wc -c",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let payload = vec![b'x'; 256 * 1024];
        let out = pipe_input(child, &payload).unwrap();
        assert!(out.status.success());
        assert_eq!(out.stderr.len(), 256 * 1024);
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            (256 * 1024).to_string()
        );
    }
}
