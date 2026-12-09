//! The foreground process of a PTY, for tab titles: its group via `tcgetpgrp` (`0` forks on the
//! hot PTY reader loop), and its short name resolved asynchronously on a coalesced worker thread.

use std::sync::mpsc::{SyncSender, sync_channel};

#[cfg(test)]
std::thread_local! {
    static THREAD_PS_SPAWNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Count of `/bin/ps` spawns executed on the *calling* thread (used by tests to prove `0` forks
/// run on `spawn_pty_reader` / `local-pty-read`).
#[cfg(test)]
pub fn thread_ps_spawns() -> usize {
    THREAD_PS_SPAWNS.with(std::cell::Cell::get)
}

/// Foreground process transition detected via `tcgetpgrp`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForegroundUpdate {
    Unchanged,
    Changed(Option<String>),
}

/// Fast zero-fork `tcgetpgrp` transition check safe for the hot PTY reader loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForegroundPidChange {
    Unchanged,
    BackToShell,
    ChildPid(u32),
}

/// Polls `tcgetpgrp` without spawning any subprocess (`< 1 µs` kernel syscall).
#[cfg(unix)]
pub fn poll_foreground_pid(
    pty_file: &std::fs::File,
    shell_pid: u32,
    last_fg_pid: &mut u32,
) -> ForegroundPidChange {
    let Ok(pid) = rustix::termios::tcgetpgrp(pty_file) else {
        return ForegroundPidChange::Unchanged;
    };
    let raw = pid.as_raw_pid();
    if raw <= 0 {
        return ForegroundPidChange::Unchanged;
    }
    let Ok(fg_pid) = u32::try_from(raw) else {
        return ForegroundPidChange::Unchanged;
    };
    if fg_pid == *last_fg_pid {
        return ForegroundPidChange::Unchanged;
    }
    *last_fg_pid = fg_pid;
    if fg_pid == shell_pid {
        ForegroundPidChange::BackToShell
    } else {
        ForegroundPidChange::ChildPid(fg_pid)
    }
}

#[cfg(not(unix))]
pub fn poll_foreground_pid(
    _pty_file: &std::fs::File,
    _shell_pid: u32,
    _last_fg_pid: &mut u32,
) -> ForegroundPidChange {
    ForegroundPidChange::Unchanged
}

/// Coalesced background resolver so `spawn_pty_reader` never blocks on `fork`/`exec` (`/bin/ps`).
pub struct ForegroundResolver {
    tx: SyncSender<Option<u32>>,
}

impl ForegroundResolver {
    pub fn spawn(on_resolved: impl Fn(Option<String>) + Send + 'static) -> Self {
        let (tx, rx) = sync_channel::<Option<u32>>(16);
        let _ = std::thread::Builder::new()
            .name("pty-fg-resolver".into())
            .spawn(move || {
                let mut last_resolved: Option<u32> = None;
                while let Ok(mut target) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        target = newer;
                    }
                    if target == last_resolved {
                        continue;
                    }
                    last_resolved = target;
                    let name = target.and_then(resolve_process_short_name);
                    on_resolved(name);
                }
            });
        Self { tx }
    }

    pub fn notify_change(&self, change: ForegroundPidChange) {
        match change {
            ForegroundPidChange::Unchanged => {}
            ForegroundPidChange::BackToShell => {
                let _ = self.tx.try_send(None);
            }
            ForegroundPidChange::ChildPid(pid) => {
                let _ = self.tx.try_send(Some(pid));
            }
        }
    }
}

/// Synchronous inspection retained for cold `BackendMsg::CheckForeground` on `WriterThread`.
#[cfg(unix)]
pub fn inspect_foreground_process(
    pty_file: &std::fs::File,
    shell_pid: u32,
    last_fg_pid: &mut u32,
) -> ForegroundUpdate {
    match poll_foreground_pid(pty_file, shell_pid, last_fg_pid) {
        ForegroundPidChange::Unchanged => ForegroundUpdate::Unchanged,
        ForegroundPidChange::BackToShell => ForegroundUpdate::Changed(None),
        ForegroundPidChange::ChildPid(pid) => {
            ForegroundUpdate::Changed(resolve_process_short_name(pid))
        }
    }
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
    #[cfg(test)]
    THREAD_PS_SPAWNS.with(|c| c.set(c.get() + 1));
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

#[cfg(not(unix))]
fn resolve_process_short_name(_pid: u32) -> Option<String> {
    None
}

#[cfg(unix)]
fn clean_proc_name(raw: &str) -> Option<String> {
    let base = raw.rsplit('/').next().unwrap_or(raw).trim();
    let stripped = base.strip_prefix('-').unwrap_or(base).trim();
    (!stripped.is_empty()).then(|| stripped.to_owned())
}

#[cfg(all(test, unix))]
mod tests {
    use super::{ForegroundPidChange, ForegroundResolver, thread_ps_spawns};
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn background_foreground_resolver_executes_zero_ps_spawns_on_caller_thread() {
        let (tx, rx) = channel();
        let resolver = ForegroundResolver::spawn(move |name| {
            let _ = tx.send(name);
        });
        resolver.notify_change(ForegroundPidChange::ChildPid(std::process::id()));
        assert!(rx.recv_timeout(Duration::from_secs(3)).unwrap().is_some());
        assert_eq!(
            thread_ps_spawns(),
            0,
            "must spawn 0 `/bin/ps` on caller thread"
        );
    }
}
