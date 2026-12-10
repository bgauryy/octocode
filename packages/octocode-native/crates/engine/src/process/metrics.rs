//! Memory and CPU time of a process and its tree.

#[cfg(target_os = "linux")]
use std::path::Path;
use std::time::Duration;

#[cfg(unix)]
use super::descendants;
#[cfg(target_os = "linux")]
use super::proc_table::{read_proc_cpu_ticks, read_proc_memory};
#[cfg(target_os = "macos")]
use crate::num::saturating_u64;

/// Kernel task info of `pid`; `None` when the process is gone.
#[cfg(target_os = "macos")]
fn task_info(pid: u32) -> Option<libc::proc_taskinfo> {
    let pid = libc::c_int::try_from(pid).ok()?;
    // SAFETY: `proc_taskinfo` is plain data; zero is a valid initial value.
    let mut info: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
    let size = libc::c_int::try_from(std::mem::size_of::<libc::proc_taskinfo>()).ok()?;
    // SAFETY: the buffer is a live `proc_taskinfo` of exactly `size` bytes,
    // the layout `PROC_PIDTASKINFO` writes.
    let written =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTASKINFO, 0, (&raw mut info).cast(), size) };
    (written == size).then_some(info)
}

/// Memory `pid` holds, in bytes (see [`memory_in_use`]); `None` when the
/// process is gone or has exited.
#[cfg(target_os = "macos")]
pub(crate) fn memory_bytes(pid: u32) -> Option<u64> {
    let pid = libc::c_int::try_from(pid).ok()?;
    // SAFETY: `rusage_info_v2` is plain data; zero is a valid initial value.
    let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
    // SAFETY: the buffer is a live `rusage_info_v2`, the layout
    // `RUSAGE_INFO_V2` writes.
    let status =
        unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, (&raw mut info).cast()) };
    if status != 0 {
        return None;
    }
    memory_in_use(&info)
}

/// The memory a `RUSAGE_INFO_V2` record says its process holds: its physical
/// footprint, which counts the pages the kernel compressed or swapped out as
/// well as those in RAM. Under memory pressure the resident size of a process
/// that holds memory it does not touch falls to almost nothing within
/// seconds, while it still holds every page. `None` once the process has
/// exited (a zombie keeps its record until it is reaped).
#[cfg(target_os = "macos")]
pub(super) fn memory_in_use(info: &libc::rusage_info_v2) -> Option<u64> {
    (info.ri_proc_exit_abstime == 0).then_some(info.ri_phys_footprint)
}

/// `mach_timebase_info_data_t` from `<mach/mach_time.h>`.
#[cfg(target_os = "macos")]
#[repr(C)]
struct MachTimebase {
    numer: u32,
    denom: u32,
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    // `libc` deprecates its binding in favour of the `mach2` crate, which
    // this one call does not justify as a dependency.
    fn mach_timebase_info(info: *mut MachTimebase) -> libc::c_int;
}

/// User plus system CPU time of `pid`, `None` when the process is gone.
/// `proc_taskinfo` reports mach absolute-time ticks, which are nanoseconds
/// only on Intel; the timebase converts them everywhere.
#[cfg(target_os = "macos")]
fn cpu_time(pid: u32) -> Option<Duration> {
    use std::sync::OnceLock;
    static TIMEBASE: OnceLock<Option<(u32, u32)>> = OnceLock::new();
    let (numer, denom) = (*TIMEBASE.get_or_init(|| {
        let mut base = MachTimebase { numer: 0, denom: 0 };
        // SAFETY: `base` is a live out-parameter of the C struct's layout.
        let status = unsafe { mach_timebase_info(&raw mut base) };
        (status == 0 && base.denom != 0).then_some((base.numer, base.denom))
    }))?;
    let info = task_info(pid)?;
    let ticks = u128::from(info.pti_total_user) + u128::from(info.pti_total_system);
    let nanos = ticks * u128::from(numer) / u128::from(denom);
    Some(Duration::from_nanos(saturating_u64(nanos)))
}

/// Memory `pid` holds, in bytes (see [`read_proc_memory`]); `None` when the
/// process is gone.
#[cfg(target_os = "linux")]
pub(crate) fn memory_bytes(pid: u32) -> Option<u64> {
    read_proc_memory(Path::new("/proc"), pid)
}

#[cfg(target_os = "linux")]
fn cpu_time(pid: u32) -> Option<Duration> {
    // SAFETY: `sysconf` has no preconditions.
    let ticks_per_second = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) })
        .ok()
        .filter(|&ticks| ticks > 0)?;
    let ticks = read_proc_cpu_ticks(Path::new("/proc"), pid)?;
    Some(Duration::from_nanos(
        ticks.saturating_mul(1_000_000_000 / ticks_per_second),
    ))
}

/// Cumulative CPU time of a server's process tree (off macOS and Linux, of
/// the server process alone), comparable between reads of the same clock.
///
/// A process that exits takes its own counters with it, so the clock keeps
/// the last CPU time it saw of every process that disappeared: the total
/// never falls when a busy helper (`cargo`, a proc-macro server) finishes.
/// On Linux a reaped child's time also reaches its parent's `cutime`, so it
/// can be counted twice, once; the clock only has to grow when work was done.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
pub struct TreeCpuClock {
    root: u32,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    seen: std::sync::Mutex<SeenCpu>,
}

/// The CPU time last seen per live process, and the sum of what the
/// processes that have exited used.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[derive(Default)]
pub(super) struct SeenCpu {
    live: std::collections::HashMap<u32, Duration>,
    exited: Duration,
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
impl TreeCpuClock {
    #[must_use]
    pub fn new(root: u32) -> Self {
        Self {
            root,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            seen: std::sync::Mutex::default(),
        }
    }

    /// `None` when the root process itself cannot be read (it exited).
    #[cfg(windows)]
    #[must_use]
    pub fn read(&self) -> Option<Duration> {
        cpu_time(self.root)
    }

    /// `None` when the root process itself cannot be read (it exited).
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[must_use]
    pub fn read(&self) -> Option<Duration> {
        let mut now = std::collections::HashMap::from([(self.root, cpu_time(self.root)?)]);
        // Every process, not a sample: a child a sample missed would read
        // as exited here, and be counted twice when it is found again.
        for pid in descendants(self.root)
            .into_iter()
            .map(|process| process.pid)
        {
            if let Some(time) = cpu_time(pid) {
                now.insert(pid, time);
            }
        }
        Some(
            self.seen
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .record(now),
        )
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl SeenCpu {
    /// The tree's total after a read that found `now` (pid → CPU time): every
    /// live process's time plus the last time seen of each one that exited.
    pub(super) fn record(&mut self, now: std::collections::HashMap<u32, Duration>) -> Duration {
        let gone = self
            .live
            .iter()
            .filter(|(pid, _)| !now.contains_key(pid))
            .map(|(_, time)| *time)
            .fold(Duration::ZERO, Duration::saturating_add);
        self.exited = self.exited.saturating_add(gone);
        self.live = now;
        self.live
            .values()
            .fold(self.exited, |total, time| total.saturating_add(*time))
    }
}

/// CPU time used by the process `root` (no tree walk off macOS and Linux);
/// `None` when it cannot be opened.
#[cfg(windows)]
fn cpu_time(root: u32) -> Option<Duration> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let filetime_100ns =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    // SAFETY: a plain open by pid; the handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, root) };
    if process.is_null() {
        return None;
    }
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: `process` is a live handle and the four out-parameters are
    // live `FILETIME`s.
    let read = unsafe {
        GetProcessTimes(
            process,
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    } != 0;
    // SAFETY: `process` was opened above and is closed exactly once.
    unsafe { CloseHandle(process) };
    read.then(|| {
        Duration::from_nanos(
            filetime_100ns(kernel)
                .saturating_add(filetime_100ns(user))
                .saturating_mul(100),
        )
    })
}

/// Memory held by `root` plus every descendant a sample of the tree finds
/// ([`super::sampled_descendants`]), in bytes (see [`memory_bytes`]); `None`
/// when `root` itself cannot be read (it exited).
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[must_use]
pub fn tree_memory_bytes(root: u32) -> Option<u64> {
    let own = memory_bytes(root)?;
    Some(
        super::sampled_descendants(root)
            .into_iter()
            .filter_map(|process| memory_bytes(process.pid))
            .fold(own, u64::saturating_add),
    )
}
