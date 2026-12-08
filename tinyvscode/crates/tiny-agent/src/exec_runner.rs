//! Subprocess spawner, pipe pump, and idle-stall / wall-timeout watchdog for [`ExecGovernor`].

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::exec::{ExecSpec, ExitOutcome, GovernorInner, ManagedSession};
use crate::proc_group::{kill_group, own_group};

const HEAVY_PREFIXES: &[&str] = &[
    "cargo", "rustc", "npm", "pnpm", "yarn", "bun", "npx", "tsc", "pytest", "go", "gradle", "mvn",
    "next", "vite", "webpack",
];

pub(crate) fn kill_session(session: &ManagedSession) {
    session.cancelled.store(true, Ordering::Release);
    let pid = u32::try_from(session.pid.load(Ordering::Acquire)).unwrap_or(0);
    if pid > 1 {
        kill_group(pid);
    }
}

fn is_heavy_build(command: &str, args: Option<&[String]>) -> bool {
    let first = Path::new(command.split_whitespace().next().unwrap_or(""))
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if HEAVY_PREFIXES.contains(&first) {
        return true;
    }
    if args.is_none() {
        return command
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
            .any(|tok| HEAVY_PREFIXES.contains(&tok));
    }
    false
}

fn build_command(spec: &ExecSpec, heavy: bool) -> Command {
    let mut cmd = if let Some(explicit_args) = &spec.args {
        #[cfg(unix)]
        if heavy && Path::new("/usr/bin/nice").is_file() {
            let mut c = Command::new("/usr/bin/nice");
            c.args(["-n", "10", "--", &spec.command]);
            c.args(explicit_args);
            c
        } else {
            let mut c = Command::new(&spec.command);
            c.args(explicit_args);
            c
        }
        #[cfg(not(unix))]
        {
            let _ = heavy;
            let mut c = Command::new(&spec.command);
            c.args(explicit_args);
            c
        }
    } else {
        #[cfg(unix)]
        {
            if heavy && Path::new("/usr/bin/nice").is_file() {
                let mut c = Command::new("/usr/bin/nice");
                c.args(["-n", "10", "--", "/bin/sh", "-c", &spec.command]);
                c
            } else {
                let mut c = Command::new("/bin/sh");
                c.args(["-c", &spec.command]);
                c
            }
        }
        #[cfg(windows)]
        {
            let _ = heavy;
            let mut c = Command::new("cmd");
            c.args(["/C", &spec.command]);
            c
        }
    };
    own_group(&mut cmd);
    cmd.current_dir(&spec.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("CI", "1")
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .env("PAGER", "cat")
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("NPM_CONFIG_YES", "true");
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
    cmd
}

fn pump_pipe(mut pipe: impl Read, session: &ManagedSession) {
    let mut chunk = [0u8; 4096];
    while let Ok(n) = pipe.read(&mut chunk) {
        if n == 0 {
            break;
        }
        session.push_bytes(&chunk[..n]);
    }
}

pub(crate) fn run_session(inner: &GovernorInner, session: &Arc<ManagedSession>, spec: &ExecSpec) {
    let heavy = is_heavy_build(&spec.command, spec.args.as_deref());
    let _permit = if heavy {
        let Some(p) = inner.build_sem.acquire(&session.cancelled) else {
            session.finish(ExitOutcome {
                exit_code: None,
                signal: Some("SIGKILL".to_owned()),
            });
            return;
        };
        Some(p)
    } else {
        None
    };

    if session.cancelled.load(Ordering::Acquire) || inner.stopped.load(Ordering::Acquire) {
        session.finish(ExitOutcome {
            exit_code: None,
            signal: Some("SIGKILL".to_owned()),
        });
        return;
    }

    let mut child = match build_command(spec, heavy).spawn() {
        Ok(c) => c,
        Err(err) => {
            session.push_bytes(format!("spawn error: {err}\n").as_bytes());
            session.finish(ExitOutcome {
                exit_code: Some(127),
                signal: None,
            });
            return;
        }
    };
    let pid = child.id();
    session.pid.store(u64::from(pid), Ordering::Release);
    if session.cancelled.load(Ordering::Acquire) {
        kill_group(pid);
    }

    let out_sess = Arc::clone(session);
    let err_sess = Arc::clone(session);
    let out_h = child
        .stdout
        .take()
        .map(|p| std::thread::spawn(move || pump_pipe(p, &out_sess)));
    let err_h = child
        .stderr
        .take()
        .map(|p| std::thread::spawn(move || pump_pipe(p, &err_sess)));

    let (status, kill_reason) = supervise_child(&mut child, pid, inner, session, spec);
    if let Some(h) = out_h {
        let _ = h.join();
    }
    if let Some(h) = err_h {
        let _ = h.join();
    }
    session.finish(classify_outcome(status, kill_reason));
}

fn supervise_child(
    child: &mut Child,
    pid: u32,
    inner: &GovernorInner,
    session: &ManagedSession,
    spec: &ExecSpec,
) -> (Option<ExitStatus>, Option<&'static str>) {
    let idle_ms = u64::try_from(inner.idle_timeout.as_millis()).unwrap_or(u64::MAX);
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return (Some(st), None),
            Ok(None) => {}
            Err(_) => return (None, None),
        }
        let now_ms = u64::try_from(session.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let last_ms = session.last_io_ms.load(Ordering::Acquire);
        let reason =
            if session.cancelled.load(Ordering::Acquire) || inner.stopped.load(Ordering::Acquire) {
                Some("SIGKILL")
            } else if now_ms.saturating_sub(last_ms) >= idle_ms {
                Some("SIGKILL (idle timeout)")
            } else if spec
                .wall_timeout
                .is_some_and(|w| session.started.elapsed() >= w)
            {
                Some("SIGKILL (wall timeout)")
            } else {
                None
            };
        if let Some(sig) = reason {
            kill_group(pid);
            let _ = child.kill();
            return (child.wait().ok(), Some(sig));
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn classify_outcome(status: Option<ExitStatus>, kill_reason: Option<&'static str>) -> ExitOutcome {
    match (status, kill_reason) {
        (_, Some(sig)) => ExitOutcome {
            exit_code: None,
            signal: Some(sig.to_owned()),
        },
        (Some(st), None) => ExitOutcome {
            exit_code: st.code(),
            signal: if st.code().is_none() {
                Some("SIGKILL".to_owned())
            } else {
                None
            },
        },
        (None, None) => ExitOutcome {
            exit_code: None,
            signal: Some("SIGKILL".to_owned()),
        },
    }
}

pub(crate) fn lossy_utf8_boundary(bytes: &[u8], truncated: bool) -> String {
    if !truncated {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let skip = bytes
        .iter()
        .take(3)
        .take_while(|&&b| (b & 0b1100_0000) == 0b1000_0000)
        .count();
    String::from_utf8_lossy(&bytes[skip..]).into_owned()
}
