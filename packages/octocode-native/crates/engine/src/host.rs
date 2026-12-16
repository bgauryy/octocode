//! Facts about the machine Octocode runs on, read once per process, and
//! where a process keeps the facts that cost it work to learn for the
//! processes after it ([`keep_facts_under`]).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The Octocode home this process keeps learned facts under.
static FACTS_HOME: OnceLock<PathBuf> = OnceLock::new();

/// Keep facts about the machine that cost a process to learn (which
/// toolchain binary a rustup proxy runs) under the Octocode `home`, for the
/// processes after this one; each fact is served only while what it was
/// learned from is unchanged. Set once, by the binary, when its settings save
/// local results for reuse; unset, facts stay in this process's memory.
pub fn keep_facts_under(home: PathBuf) {
    let _ = FACTS_HOME.set(home);
}

/// The home [`keep_facts_under`] named; `None` keeps facts in memory only.
pub fn facts_home() -> Option<&'static Path> {
    FACTS_HOME.get().map(PathBuf::as_path)
}

/// Memory available to this process in MiB (the host's physical memory, or the
/// smaller limit of a cgroup it belongs to, ancestors included), `None` where
/// it cannot be read.
/// Language-server caps and the runtime's memory budget derive from it.
pub fn memory_mb() -> Option<u64> {
    static HOST: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *HOST.get_or_init(read_memory_mb)
}

#[cfg(target_os = "macos")]
fn read_memory_mb() -> Option<u64> {
    let mut bytes: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: `hw.memsize` is a NUL-terminated name and `bytes`/`size` are a
    // valid out-buffer of `size` bytes.
    let status = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            std::ptr::from_mut(&mut bytes).cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0 && bytes > 0).then_some(bytes / (1024 * 1024))
}

#[cfg(target_os = "linux")]
fn read_memory_mb() -> Option<u64> {
    linux::memory_mb(&|path: &std::path::Path| std::fs::read_to_string(path).ok())
}

#[cfg(target_os = "windows")]
fn read_memory_mb() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: `status` is a zeroed MEMORYSTATUSEX whose `dwLength` is set, as
    // the call requires; it only writes within the struct.
    let total = unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).ok()?;
        (GlobalMemoryStatusEx(&raw mut status) != 0).then_some(status.ullTotalPhys)?
    };
    (total > 0).then_some(total / (1024 * 1024))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn read_memory_mb() -> Option<u64> {
    None
}

#[cfg(any(target_os = "linux", test))]
mod linux;

#[cfg(test)]
mod tests;
