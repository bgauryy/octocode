//! The foreground process of a PTY, for tab titles: its group via `tcgetpgrp`, its name only
//! when the group changes.

/// Foreground process transition detected via `tcgetpgrp`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForegroundUpdate {
    Unchanged,
    Changed(Option<String>),
}

/// Checks the PTY foreground process group in 100% safe Rust (`rustix::termios::tcgetpgrp`),
/// resolving the process short name only when `fg_pgid` changes.
#[cfg(unix)]
pub fn inspect_foreground_process(
    pty_file: &std::fs::File,
    shell_pid: u32,
    last_fg_pid: &mut u32,
) -> ForegroundUpdate {
    let Ok(pid) = rustix::termios::tcgetpgrp(pty_file) else {
        return ForegroundUpdate::Unchanged;
    };
    let raw = pid.as_raw_pid();
    if raw <= 0 {
        return ForegroundUpdate::Unchanged;
    }
    let Ok(fg_pid) = u32::try_from(raw) else {
        return ForegroundUpdate::Unchanged;
    };
    if fg_pid == *last_fg_pid {
        return ForegroundUpdate::Unchanged;
    }
    *last_fg_pid = fg_pid;
    if fg_pid == shell_pid {
        return ForegroundUpdate::Changed(None);
    }
    ForegroundUpdate::Changed(resolve_process_short_name(fg_pid))
}

#[cfg(not(unix))]
pub fn inspect_foreground_process(
    _pty_file: &std::fs::File,
    _shell_pid: u32,
    _last_fg_pid: &mut u32,
) -> ForegroundUpdate {
    ForegroundUpdate::Unchanged
}

#[cfg(target_os = "linux")]
#[cold]
fn resolve_process_short_name(pid: u32) -> Option<String> {
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    clean_proc_name(comm.trim())
}

#[cfg(all(unix, not(target_os = "linux")))]
#[cold]
fn resolve_process_short_name(pid: u32) -> Option<String> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    clean_proc_name(text.trim())
}

#[cfg(unix)]
fn clean_proc_name(raw: &str) -> Option<String> {
    let base = raw.rsplit('/').next().unwrap_or(raw).trim();
    let stripped = base.strip_prefix('-').unwrap_or(base).trim();
    (!stripped.is_empty()).then(|| stripped.to_owned())
}
