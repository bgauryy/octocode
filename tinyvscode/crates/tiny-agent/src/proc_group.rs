//! Safe process-group isolation and termination without `unsafe` or `libc`.

use std::process::{Command, Stdio};

/// Places `cmd` into its own process group so `kill_group(child.id())` terminates the
/// child and any descendants (`cargo`, `node`, shell helpers) it spawned.
pub fn own_group(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW (0x0800_0000) | CREATE_NEW_PROCESS_GROUP (0x0000_0200)
        cmd.creation_flags(0x0800_0200);
    }
}

/// Lowers scheduling priority for heavy background build commands on Windows while preserving
/// process-group isolation and `CREATE_NO_WINDOW`.
pub fn apply_heavy_priority(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // BELOW_NORMAL_PRIORITY_CLASS (0x0000_4000) | CREATE_NO_WINDOW (0x0800_0000)
        // | CREATE_NEW_PROCESS_GROUP (0x0000_0200)
        cmd.creation_flags(0x0000_4000 | 0x0800_0000 | 0x0000_0200);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Force-kills the entire process group led by `pid` on Unix (`kill -s KILL -- -<pid>`)
/// or the process tree rooted at `pid` on Windows (`taskkill /T /F /PID <pid>`).
pub fn kill_group(pid: u32) {
    if pid <= 1 {
        return;
    }
    #[cfg(unix)]
    {
        let _ = Command::new("/bin/kill")
            .args(["-s", "KILL", "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        use std::path::PathBuf;
        let root = std::env::var_os("SystemRoot")
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        let _ = Command::new(root.join(r"System32\taskkill.exe"))
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Checks whether a process `pid` currently exists (used by process-group reap tests).
#[cfg(all(test, unix))]
pub fn is_pid_alive(pid: u32) -> bool {
    if pid <= 1 {
        return false;
    }
    Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
