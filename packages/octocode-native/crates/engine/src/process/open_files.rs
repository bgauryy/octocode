//! The open-file limit. A process started by launchd or systemd gets a low
//! soft limit (256 on macOS, 1024 on Linux) below a much higher hard one,
//! leaving it to each program to raise its own: parallel walks and reads,
//! language-server pipes, the daemon's client sockets and HTTP connections
//! share it, and past it every open fails with `EMFILE`.
//!
//! The binary raises the soft limit to the hard one at start
//! ([`raise_open_file_limit`]), within the system's per-process ceiling
//! (`kern.maxfilesperproc` on macOS, where a higher soft limit is refused).
//! A child gets the limit back as the process was given it, on every Unix
//! ([`super::command`], the one constructor of child processes): programs
//! written for the default may size tables by it, close every descriptor
//! below it, or `select` on descriptors under `FD_SETSIZE`. Restoring runs
//! in the child before `exec`, so a child of a process that raised its limit
//! starts by `fork` and `exec` rather than `posix_spawn` (measured on macOS:
//! 0.9 ms more per spawn at 50 MB resident, 2 ms at 1.5 GB); a process
//! started with its limit already high raises nothing and restores nothing.

/// The soft limit this process was started with, once it raised its own.
#[cfg(unix)]
static INHERITED_SOFT: std::sync::OnceLock<libc::rlim_t> = std::sync::OnceLock::new();

/// Raise this process's soft open-file limit as far as the system allows.
/// Best effort: a limit that cannot be read or raised stays as it is.
/// Called once, by the binary, before any work starts.
pub fn raise_open_file_limit() {
    #[cfg(unix)]
    {
        let Some(limit) = current() else {
            return;
        };
        let target = raised(limit.rlim_cur, limit.rlim_max, ceiling());
        if target <= limit.rlim_cur {
            return;
        }
        let wanted = libc::rlimit {
            rlim_cur: target,
            rlim_max: limit.rlim_max,
        };
        // SAFETY: `setrlimit` reads one `rlimit` through a valid pointer.
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raw const wanted) } == 0 {
            let _ = INHERITED_SOFT.set(limit.rlim_cur);
        }
    }
}

/// The soft limit to give a child: the one this process was started with,
/// when it raised its own; `None` when it did not.
#[cfg(unix)]
pub(super) fn inherited() -> Option<libc::rlim_t> {
    INHERITED_SOFT.get().copied()
}

/// Start the child `command` runs with `soft` as its soft open-file limit,
/// its hard one unchanged; nothing changes for `None`.
#[cfg(unix)]
pub(super) fn for_child(command: &mut std::process::Command, soft: Option<libc::rlim_t>) {
    let Some(soft) = soft else {
        return;
    };
    use std::os::unix::process::CommandExt;
    // SAFETY: runs in the forked child before `exec`, calling only
    // `getrlimit` and `setrlimit` (async-signal-safe) on a `Copy` value
    // captured before `fork()`: no allocation, no lock.
    unsafe {
        command.pre_exec(move || {
            restore_soft(soft);
            Ok(())
        });
    }
}

/// Give the calling process `soft` as its soft open-file limit, its hard
/// limit unchanged. Only `getrlimit` and `setrlimit`, so a forked child may
/// call it before `exec`. Best effort: a child keeps the raised limit when
/// either call fails.
#[cfg(unix)]
fn restore_soft(soft: libc::rlim_t) {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `getrlimit` writes one `rlimit` through a valid pointer.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) } != 0 {
        return;
    }
    limit.rlim_cur = soft.min(limit.rlim_max);
    // SAFETY: `setrlimit` reads one `rlimit` through a valid pointer.
    unsafe {
        libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit);
    }
}

#[cfg(unix)]
fn current() -> Option<libc::rlimit> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `getrlimit` writes one `rlimit` through a valid pointer.
    (unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) } == 0).then_some(limit)
}

/// The soft limit to ask for: the hard limit, within `ceiling`, and never
/// below the soft limit the process already has.
#[cfg(any(test, unix))]
pub(crate) fn raised<T: Ord + Copy>(soft: T, hard: T, ceiling: Option<T>) -> T {
    let allowed = ceiling.map_or(hard, |ceiling| hard.min(ceiling));
    soft.max(allowed)
}

/// The most descriptors the system lets one process have, where a soft limit
/// above it is refused rather than clamped.
#[cfg(target_os = "macos")]
fn ceiling() -> Option<libc::rlim_t> {
    let mut value: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>();
    // SAFETY: the name is NUL-terminated, and `sysctlbyname` writes at most
    // `size` bytes into `value`, an integer of that size.
    let status = unsafe {
        libc::sysctlbyname(
            c"kern.maxfilesperproc".as_ptr(),
            (&raw mut value).cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return None;
    }
    libc::rlim_t::try_from(value).ok()
}

#[cfg(all(unix, not(target_os = "macos")))]
const fn ceiling() -> Option<libc::rlim_t> {
    None
}

#[cfg(test)]
mod tests;
