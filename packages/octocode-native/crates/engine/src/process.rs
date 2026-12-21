//! Process containment and tree inspection for spawned commands: the
//! descendants of a pid (following parent links, so a child that called
//! `setsid` and left the process group is still found), the memory they
//! hold and their CPU time, and a freeze-then-kill teardown of the whole tree
//! that signals a descendant only while its pid still names it.
//!
//! Implemented on macOS (`libproc`) and Linux (`/proc`); Windows reads the
//! server process's own CPU time. Elsewhere the tree walk finds nothing,
//! there is no memory or CPU reader, and teardown falls back to the process
//! group.

#[cfg(target_os = "linux")]
use std::path::Path;

#[cfg(any(test, unix))]
mod identity;
mod job;
mod metrics;
mod open_files;
// The Linux `/proc` readers; the synthetic-tree tests run them on every host.
#[cfg(any(test, target_os = "linux"))]
mod proc_table;
mod teardown;

#[cfg(any(test, unix))]
pub use identity::Process;
#[cfg(unix)]
pub use identity::parent_pid;
pub use job::Job;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
pub use metrics::TreeCpuClock;
/// This process's footprint: the memory it holds, in bytes (the physical
/// footprint on macOS, resident plus swapped-out memory on Linux); `None`
/// where it cannot be read.
#[must_use]
pub fn own_memory_bytes() -> Option<u64> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        metrics::memory_bytes(std::process::id())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub use metrics::tree_memory_bytes;
pub use open_files::raise_open_file_limit;
#[cfg(any(test, target_os = "linux"))]
use proc_table::{children_from_table, read_proc_table};
#[cfg(unix)]
pub use teardown::exited_without_reaping;
#[cfg(unix)]
pub use teardown::wait_for_exit_without_reaping;
pub use teardown::{
    TreeSnapshot, kill_tree, kill_tree_blocking, kill_tree_blocking_with, kill_tree_with,
};

/// Upper bound on the processes one tree walk visits, so a fork bomb cannot
/// make the walk itself unbounded.
#[cfg(any(test, unix))]
const MAX_TREE_PROCESSES: usize = 4_096;

/// Every descendant of `root` (not `root` itself), breadth-first, each with
/// the start time read alongside its parent link. Parent links are followed,
/// not the process group or session, so descendants that called `setsid` are
/// included. A child whose parent already exited has been re-parented away
/// and cannot be found this way; callers snapshot the tree before killing any
/// of it.
#[cfg(unix)]
pub fn descendants(root: u32) -> Vec<Process> {
    walk_descendants(root, children_lookup())
}

/// [`descendants`] for sampling the tree, as memory watchdogs do every few
/// seconds. On Linux from each parent's `children` files, which read only
/// the tree where [`descendants`] reads every process on the host; a child
/// the kernel misses while others start or exit during the read is counted
/// by the next sample. Elsewhere the same walk as [`descendants`]. Never for
/// teardown, which must find every process.
#[cfg(unix)]
pub(crate) fn sampled_descendants(root: u32) -> Vec<Process> {
    #[cfg(target_os = "linux")]
    {
        walk_descendants(root, proc_table::sampled_children(Path::new("/proc")))
    }
    #[cfg(not(target_os = "linux"))]
    {
        descendants(root)
    }
}

/// The one tree walk shared by every platform: `children_of(pid)` yields
/// the direct children of `pid` (from `libproc` on macOS, from a `/proc`
/// snapshot on Linux). Pure over the lookup, so cycles (a self-parented or
/// looping table), duplicates, and the [`MAX_TREE_PROCESSES`] bound are
/// covered by tests on every host. `root` is never reported.
#[cfg(any(test, unix))]
fn walk_descendants(root: u32, mut children_of: impl FnMut(u32) -> Vec<Process>) -> Vec<Process> {
    let mut seen = std::collections::HashSet::from([root]);
    let mut found = Vec::new();
    let mut frontier = std::collections::VecDeque::from([root]);
    while let Some(parent) = frontier.pop_front() {
        for child in children_of(parent) {
            if !seen.insert(child.pid) {
                continue;
            }
            if found.len() >= MAX_TREE_PROCESSES {
                return found;
            }
            found.push(child);
            frontier.push_back(child.pid);
        }
    }
    found
}

/// `pid → direct children` for the current platform. Each listed pid is
/// kept only if its own record still names `parent`, so a pid recycled
/// between the listing and the read is not mistaken for a child.
#[cfg(target_os = "macos")]
fn children_lookup() -> impl Fn(u32) -> Vec<Process> {
    |parent| {
        /// `PROC_PPID_ONLY` from `<libproc.h>` (not exported by `libc`).
        const PROC_PPID_ONLY: u32 = 6;
        let mut pids = vec![0 as libc::pid_t; 256];
        loop {
            let Ok(bytes) = libc::c_int::try_from(pids.len() * std::mem::size_of::<libc::pid_t>())
            else {
                return Vec::new();
            };
            // SAFETY: the buffer holds `bytes` writable bytes of `pid_t`s.
            let written = unsafe {
                libc::proc_listpids(PROC_PPID_ONLY, parent, pids.as_mut_ptr().cast(), bytes)
            };
            let Ok(written) = usize::try_from(written) else {
                return Vec::new();
            };
            let count = written / std::mem::size_of::<libc::pid_t>();
            if count < pids.len() || pids.len() >= MAX_TREE_PROCESSES {
                return pids[..count.min(pids.len())]
                    .iter()
                    .filter_map(|&pid| u32::try_from(pid).ok())
                    .filter(|&pid| pid != 0)
                    .filter_map(|pid| {
                        let (ppid, start) = identity::bsd_record(pid)?;
                        (ppid == parent).then_some(Process { pid, start })
                    })
                    .collect();
            }
            pids.resize(pids.len() * 2, 0);
        }
    }
}

#[cfg(target_os = "linux")]
fn children_lookup() -> impl Fn(u32) -> Vec<Process> {
    // One `/proc` scan per walk.
    children_from_table(read_proc_table(Path::new("/proc")))
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
fn children_lookup() -> impl Fn(u32) -> Vec<Process> {
    |_| Vec::new()
}

/// A child process of `program`: every child starts here, with the limits
/// this process was started with. A soft open-file limit this process
/// raised ([`raise_open_file_limit`]) goes back to the one it was given:
/// programs written for the default may size tables by it, close every
/// descriptor below it, or `select` on descriptors under `FD_SETSIZE`. The
/// caller states the child's environment and its bound.
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "the one constructor of child processes; each caller states the child's environment and bound"
    )
)]
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    inherit_open_files(&mut command);
    command
}

/// Give a child the open-file limit the runtime inherited ([`open_files`]).
#[cfg(unix)]
fn inherit_open_files(command: &mut std::process::Command) {
    open_files::for_child(command, open_files::inherited());
}

/// Windows has no open-file limit to hand on: a child starts with the
/// system's own.
#[cfg(not(unix))]
fn inherit_open_files(_command: &mut std::process::Command) {}

/// Give a long-lived child its own process group before spawning it, without
/// Linux's thread-bound `PR_SET_PDEATHSIG`. On Linux `PR_SET_PDEATHSIG` fires
/// when the *spawning OS thread* exits rather than only on parent-process exit,
/// so pooled children that outlive a transient worker or blocking thread (such
/// as language servers) use this helper and rely on pipe EOF plus explicit
/// process-group teardown ([`kill_tree`]). Windows containment is attached
/// immediately after spawn through [`Job`]. The child is one [`command`]
/// started.
pub fn contain_long_lived(command: &mut std::process::Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = command;
}

/// Give a short-lived synchronous child its own process group before spawning
/// it ([`contain_long_lived`]), and on Linux ask the kernel to `SIGKILL` the
/// child if its spawning thread or parent process dies abruptly. Use only when
/// the spawning OS thread stays alive until the child exits; long-lived pooled
/// children must use [`contain_long_lived`]. Windows containment is attached
/// immediately after spawn through [`Job`]. The child is one [`command`]
/// started.
pub fn contain(command: &mut std::process::Command) {
    contain_long_lived(command);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: `getpid()` has no preconditions and reads the parent
        // process ID before `fork()` so the child can close the race window
        // where the parent dies between `fork()` and `prctl`.
        let parent_pid = unsafe { libc::getpid() };
        // SAFETY: `pre_exec` runs in the forked child before `exec` using
        // only async-signal-safe `libc` syscalls (`prctl`, `getppid`,
        // `_exit`) on `Copy` integer state captured before `fork()`,
        // without heap allocation or lock acquisition.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() != parent_pid {
                    libc::_exit(1);
                }
                Ok(())
            });
        }
    }
}

#[cfg(test)]
mod tests;
