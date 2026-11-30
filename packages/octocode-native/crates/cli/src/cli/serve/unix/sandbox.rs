//! What confines this process's file access: a sandbox the OS applies to it
//! and to every process it starts, the warm server included. Processes that
//! answer differently may read different files, so they never share a
//! server ([`super::identity::process_identity`]).

/// This process's confinement as the OS reports it.
#[derive(Debug)]
pub(super) struct Sandbox {
    /// One line per confinement detected; equal text is an equal confinement
    /// as far as the OS tells.
    pub(super) key: String,
    /// Whether equal [`Sandbox::key`]s mean equal file access. A profile the
    /// OS cannot identify makes two different sandboxes look alike, so such
    /// a process must not share a server.
    pub(super) identifiable: bool,
}

/// Computed once: a process stays in the sandbox it was started in, and
/// Octocode enters none.
fn sandbox() -> &'static Sandbox {
    static SANDBOX: std::sync::OnceLock<Sandbox> = std::sync::OnceLock::new();
    SANDBOX.get_or_init(detect)
}

/// This process's sandbox, as one line per confinement it detects.
pub(super) fn current() -> &'static str {
    &sandbox().key
}

/// Whether this process may use a warm server: false inside a sandbox whose
/// profile the OS cannot identify, where a server shared with another
/// sandbox would read for one client what only the other may read. Such a
/// call runs in process, under its own sandbox.
pub(super) fn identifiable() -> bool {
    sandbox().identifiable
}

/// macOS: whether a Seatbelt profile (`sandbox-exec`, the App Sandbox)
/// confines this process. The profile itself cannot be read, so a sandboxed
/// process is not [`identifiable`].
#[cfg(target_os = "macos")]
fn detect() -> Sandbox {
    unsafe extern "C" {
        // libsystem_sandbox, part of libSystem: 1 when `pid` runs under a
        // sandbox profile, else 0.
        fn sandbox_check(
            pid: libc::pid_t,
            operation: *const libc::c_char,
            filter: libc::c_int,
            ...
        ) -> libc::c_int;
    }
    // SAFETY: a null operation with the no-filter type (0) asks only whether
    // the process is sandboxed and reads no further argument.
    let sandboxed = unsafe { sandbox_check(libc::getpid(), std::ptr::null(), 0) };
    Sandbox {
        key: format!("seatbelt={sandboxed}"),
        identifiable: sandboxed == 0,
    }
}

/// Linux: read from `/proc/self` ([`from_proc`]).
#[cfg(target_os = "linux")]
fn detect() -> Sandbox {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mounts = std::fs::read_link("/proc/self/ns/mnt")
        .map(|link| link.display().to_string())
        .unwrap_or_default();
    let label = std::fs::read_to_string("/proc/self/attr/current").unwrap_or_default();
    from_proc(&status, &mounts, &label)
}

/// A Linux process's confinement from its `/proc/self/status` text, mount
/// namespace link and security label. Keyed: the seccomp mode, the
/// no-new-privileges flag, the mount namespace (a file view of its own:
/// containers, bubblewrap) and the AppArmor/SELinux label, whose policy the
/// label names. Seccomp filters cannot inspect paths, so a seccomp mode
/// alone keeps a process identifiable (a container's default profile).
/// Landlock restricts paths by rules `/proc` does not show, and it (like
/// bubblewrap) needs no-new-privileges, so a process with that flag set, or
/// unknown, is not identifiable and runs in process.
#[cfg(any(test, target_os = "linux"))]
pub(super) fn from_proc(status: &str, mounts: &str, label: &str) -> Sandbox {
    let field = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .map_or("?", str::trim)
            .to_owned()
    };
    let no_new_privs = field("NoNewPrivs:");
    Sandbox {
        key: format!(
            "seccomp={}\nno_new_privs={no_new_privs}\nmounts={mounts}\nlabel={}",
            field("Seccomp:"),
            label.trim_end_matches(['\0', '\n'])
        ),
        identifiable: no_new_privs == "0",
    }
}

/// Other Unix systems: no sandbox this module can detect.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn detect() -> Sandbox {
    Sandbox {
        key: String::new(),
        identifiable: true,
    }
}
