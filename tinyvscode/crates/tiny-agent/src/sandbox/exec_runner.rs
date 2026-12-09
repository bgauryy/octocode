//! Subprocess spawner, pipe pump, and idle-stall / wall-timeout watchdog for [`ExecGovernor`].

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::exec::{ExecSpec, ExitOutcome, GovernorInner, ManagedSession};
use crate::proc_group::{apply_heavy_priority, kill_group, own_group};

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

const SHELL_AND_ENV_WRAPPERS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "fish",
    "cmd",
    "cmd.exe",
    "powershell",
    "powershell.exe",
    "pwsh",
    "pwsh.exe",
    "env",
    "nice",
    "ionice",
    "taskpolicy",
];

fn exe_stem(token: &str) -> &str {
    let trimmed = token.trim_matches(['"', '\'']);
    let file = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    if file.len() > 4
        && (file[file.len() - 4..].eq_ignore_ascii_case(".exe")
            || file[file.len() - 4..].eq_ignore_ascii_case(".cmd"))
    {
        &file[..file.len() - 4]
    } else {
        file
    }
}

fn is_env_assignment(token: &str) -> bool {
    let Some((lhs, _)) = token.split_once('=') else {
        return false;
    };
    !lhs.is_empty()
        && lhs
            .bytes()
            .enumerate()
            .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit()))
}

/// Checks command-position tokens in shell pipelines/lists (plus `# <tool>` test directives) so
/// prose arguments (`echo "let's go next"`) or directory segments (`/Users/me/go/src`) do not
/// falsely acquire heavy build slots.
pub(crate) fn script_invokes_heavy_tool(text: &str) -> bool {
    for segment in text.split(['\n', ';', '|', '&', '(', '`']) {
        let trimmed = segment.trim_start();
        if let Some(comment) = trimmed.strip_prefix('#') {
            if comment
                .split_whitespace()
                .next()
                .is_some_and(|w| HEAVY_PREFIXES.contains(&exe_stem(w)))
            {
                return true;
            }
            continue;
        }
        let mut words = trimmed.split_whitespace().peekable();
        while let Some(&word) = words.peek() {
            if is_env_assignment(word) {
                words.next();
                continue;
            }
            let stem = exe_stem(word);
            if SHELL_AND_ENV_WRAPPERS.contains(&stem) {
                words.next();
                while words.peek().is_some_and(|w| w.starts_with('-')) {
                    words.next();
                }
                continue;
            }
            break;
        }
        if let Some(cmd_word) = words.next()
            && HEAVY_PREFIXES.contains(&exe_stem(cmd_word))
        {
            return true;
        }
    }
    false
}

pub(crate) fn is_heavy_build(command: &str, args: Option<&[String]>) -> bool {
    let first = exe_stem(command.split_whitespace().next().unwrap_or(""));
    if HEAVY_PREFIXES.contains(&first) {
        return true;
    }
    match args {
        None => script_invokes_heavy_tool(command),
        Some(explicit) if SHELL_AND_ENV_WRAPPERS.contains(&first) => {
            explicit.iter().any(|arg| script_invokes_heavy_tool(arg))
        }
        Some(_) => false,
    }
}

/// Wraps a heavy build command with OS kernel background `QoS`:
/// - macOS: `taskpolicy -b` (`PRIO_DARWIN_BG` efficiency-core + background disk/net `QoS`), falling
///   back to `/usr/bin/nice -n 10`
/// - Linux: `/usr/bin/ionice -c 3 /usr/bin/nice -n 10`, falling back to `/usr/bin/nice -n 10`
/// - Other platforms: leaves the command unchanged (Windows sets `BELOW_NORMAL_PRIORITY_CLASS`).
pub(crate) fn wrap_heavy_qos_command(program: &str, args: &[String]) -> (String, Vec<String>) {
    #[cfg(target_os = "macos")]
    for candidate in ["/usr/bin/taskpolicy", "/usr/sbin/taskpolicy"] {
        if Path::new(candidate).exists() {
            let mut wrapped = Vec::with_capacity(args.len() + 2);
            wrapped.push("-b".to_owned());
            wrapped.push(program.to_owned());
            wrapped.extend(args.iter().cloned());
            return (candidate.to_owned(), wrapped);
        }
    }

    #[cfg(target_os = "linux")]
    if Path::new("/usr/bin/ionice").exists() && Path::new("/usr/bin/nice").exists() {
        let mut wrapped = Vec::with_capacity(args.len() + 5);
        wrapped.extend([
            "-c".to_owned(),
            "3".to_owned(),
            "/usr/bin/nice".to_owned(),
            "-n".to_owned(),
            "10".to_owned(),
            program.to_owned(),
        ]);
        wrapped.extend(args.iter().cloned());
        return ("/usr/bin/ionice".to_owned(), wrapped);
    }

    #[cfg(unix)]
    if Path::new("/usr/bin/nice").exists() {
        let mut wrapped = Vec::with_capacity(args.len() + 3);
        wrapped.extend(["-n".to_owned(), "10".to_owned(), program.to_owned()]);
        wrapped.extend(args.iter().cloned());
        return ("/usr/bin/nice".to_owned(), wrapped);
    }

    (program.to_owned(), args.to_vec())
}

fn build_command(spec: &ExecSpec, heavy: bool) -> Command {
    let (raw_prog, raw_args) = if let Some(explicit_args) = &spec.args {
        (spec.command.clone(), explicit_args.clone())
    } else {
        #[cfg(unix)]
        {
            (
                "/bin/sh".to_owned(),
                vec!["-c".to_owned(), spec.command.clone()],
            )
        }
        #[cfg(windows)]
        {
            (
                "cmd".to_owned(),
                vec!["/C".to_owned(), spec.command.clone()],
            )
        }
    };
    let (prog, args) = if heavy {
        wrap_heavy_qos_command(&raw_prog, &raw_args)
    } else {
        (raw_prog, raw_args)
    };
    let mut cmd = Command::new(&prog);
    crate::child_env::baseline(&mut cmd);
    cmd.args(&args);
    own_group(&mut cmd);
    if heavy {
        apply_heavy_priority(&mut cmd);
    }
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

pub(crate) fn run_session(
    inner: &GovernorInner,
    session: &Arc<ManagedSession>,
    spec: &ExecSpec,
    background: bool,
) -> ExitOutcome {
    let heavy = is_heavy_build(&spec.command, spec.args.as_deref());
    let _permit = if heavy && !background {
        let Some(p) = inner.build_sem.acquire(&session.cancelled) else {
            return ExitOutcome {
                exit_code: None,
                signal: Some("SIGKILL".to_owned()),
            };
        };
        Some(p)
    } else {
        None
    };

    if session.cancelled.load(Ordering::Acquire) || inner.stopped.load(Ordering::Acquire) {
        return ExitOutcome {
            exit_code: None,
            signal: Some("SIGKILL".to_owned()),
        };
    }

    let mut child = match build_command(spec, heavy).spawn() {
        Ok(c) => c,
        Err(err) => {
            session.push_bytes(format!("spawn error: {err}\n").as_bytes());
            return ExitOutcome {
                exit_code: Some(127),
                signal: None,
            };
        }
    };
    let pid = child.id();
    session.pid.store(u64::from(pid), Ordering::Release);
    if session.cancelled.load(Ordering::Acquire) {
        kill_group(pid);
    }

    let out_sess = Arc::clone(session);
    let err_sess = Arc::clone(session);
    let (out_tx, out_rx) = std::sync::mpsc::sync_channel(1);
    let (err_tx, err_rx) = std::sync::mpsc::sync_channel(1);
    if let Some(p) = child.stdout.take() {
        std::thread::spawn(move || {
            pump_pipe(p, &out_sess);
            let _ = out_tx.send(());
        });
    }
    if let Some(p) = child.stderr.take() {
        std::thread::spawn(move || {
            pump_pipe(p, &err_sess);
            let _ = err_tx.send(());
        });
    }

    let (status, kill_reason) = supervise_child(&mut child, pid, inner, session, spec);
    let drain_wait = if kill_reason.is_some() {
        Duration::from_millis(100)
    } else {
        Duration::from_millis(200)
    };
    let _ = out_rx.recv_timeout(drain_wait);
    let _ = err_rx.recv_timeout(drain_wait);
    classify_outcome(status, kill_reason)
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
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => {
                kill_group(pid);
                let _ = child.kill();
                return (child.wait().ok(), Some("SIGKILL"));
            }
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
