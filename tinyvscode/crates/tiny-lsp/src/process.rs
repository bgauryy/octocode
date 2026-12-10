//! Running helper programs for detection and installs: each in its own process group (so a
//! cancel or a timeout stops its children too), with standard input closed and an explicit
//! program path, and finding programs on a search path without touching the process
//! environment.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

mod dir_index;

/// How often a waiting loop looks at a child.
pub(crate) const POLL: Duration = Duration::from_millis(20);

/// Makes the command the leader of a new process group (Unix), so [`kill_group`] reaches every
/// process it starts.
pub(crate) fn own_group(command: &mut Command) -> &mut Command {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

/// Stops a child started with [`own_group`] and everything it started: on Unix its process
/// group; on Windows its process tree (`taskkill /T`, which finds descendants through the
/// still-running parent, so this runs before the child itself is killed). Waits only for
/// `taskkill`, never for the processes.
pub(crate) fn kill_group(pid: u32) {
    #[cfg(unix)]
    if let Ok(raw) = i32::try_from(pid)
        && let Some(pgid) = rustix::process::Pid::from_raw(raw)
    {
        let _ = rustix::process::kill_process_group(pgid, rustix::process::Signal::KILL);
    }
    #[cfg(not(unix))]
    {
        // A tree that is already gone, or no `taskkill`: the caller still kills the child.
        let _ = tree_kill(pid).status();
    }
}

/// `taskkill /T /F /PID <pid>`: forcibly ends a Windows process and its descendants. The
/// program is the system's own copy (`%SystemRoot%\System32\taskkill.exe`), not one a
/// search path or a workspace could put first; it runs without a console window.
#[cfg_attr(
    all(unix, not(test)),
    expect(
        dead_code,
        reason = "Windows only; built everywhere so its test runs everywhere"
    )
)]
pub(crate) fn tree_kill(pid: u32) -> Command {
    let program = std::env::var_os("SystemRoot").map_or_else(
        || PathBuf::from("taskkill.exe"),
        |root| PathBuf::from(root).join("System32").join("taskkill.exe"),
    );
    let mut command = Command::new(program);
    command
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// `CREATE_NO_WINDOW`: no console flashes up for the helper.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Whether a process still exists (signal 0 only checks).
#[cfg(all(test, unix))]
pub(crate) fn alive(pid: i32) -> bool {
    rustix::process::Pid::from_raw(pid)
        .is_some_and(|target| rustix::process::test_kill_process(target).is_ok())
}

/// Kills the child's group (tree, on Windows) and the child, and reaps it.
pub(crate) fn stop(child: &mut Child) {
    kill_group(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

/// Whether `path` is a file this user may execute.
pub(crate) fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    meta.is_file()
}

/// The program's path: itself when it names a path (it holds a separator), otherwise the first
/// executable of that name in `search_path` (a `PATH`-style list). Folder listings come from
/// [`dir_index`], so a lookup costs one `stat` per folder once the listings are warm.
pub fn which(program: &str, search_path: &OsStr) -> Option<PathBuf> {
    if program.is_empty() {
        return None;
    }
    if program.contains('/') || program.contains(std::path::MAIN_SEPARATOR) {
        let path = PathBuf::from(program);
        return is_executable(&path).then_some(path);
    }
    let suffixes = executable_suffixes();
    std::env::split_paths(search_path).find_map(|dir| {
        suffixes.iter().find_map(|suffix| {
            let name = format!("{program}{suffix}");
            if !dir_index::lists(&dir, &name) {
                return None;
            }
            let candidate = dir.join(name);
            is_executable(&candidate).then_some(candidate)
        })
    })
}

/// The suffixes a program name may carry: Windows' `PATHEXT` (`.ps1` and other entries
/// `cmd.exe` cannot start are skipped), then the bare name; elsewhere only the bare name.
fn executable_suffixes() -> Vec<String> {
    if !cfg!(windows) {
        return vec![String::new()];
    }
    let pathext = std::env::var("PATHEXT").unwrap_or_default();
    let mut suffixes: Vec<String> = pathext
        .split(';')
        .map(str::to_ascii_lowercase)
        .filter(|ext| matches!(ext.as_str(), ".exe" | ".com" | ".cmd" | ".bat"))
        .collect();
    if suffixes.is_empty() {
        suffixes = [".exe", ".cmd", ".bat"].map(str::to_owned).to_vec();
    }
    suffixes.push(String::new());
    suffixes
}

/// `PATH`-style list of `dirs`, without repeats, in order.
pub(crate) fn join_paths(dirs: impl IntoIterator<Item = PathBuf>) -> OsString {
    let mut seen = Vec::new();
    for dir in dirs {
        if !dir.as_os_str().is_empty() && !seen.contains(&dir) {
            seen.push(dir);
        }
    }
    std::env::join_paths(seen).unwrap_or_default()
}

/// Runs `program` with `args` in `cwd` and returns its standard output when it exits with
/// success within `within`; past that the process group is killed and the answer is `None`.
pub(crate) fn run_bounded(
    program: &Path,
    args: &[String],
    cwd: &Path,
    within: Duration,
) -> Option<String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    bounded_stdout(&mut command, within)
}

/// Reads installed CLI version information without passing provider credentials to the child.
pub fn installed_version(program: &str, cwd: &Path) -> Option<(PathBuf, String)> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path =
        std::env::join_paths(std::env::split_paths(&path).filter(|dir| dir.is_absolute())).ok()?;
    let resolved = which(program, &path).filter(|path| path.is_absolute())?;
    let mut command = Command::new(&resolved);
    command
        .arg("--version")
        .env_clear()
        .env("PATH", path)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
    let output = bounded_stdout(&mut command, Duration::from_secs(5))?;
    let first = output
        .lines()
        .next()?
        .chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect();
    Some((resolved, first))
}

fn bounded_stdout(command: &mut Command, within: Duration) -> Option<String> {
    let mut child = own_group(command).spawn().ok()?;
    let pid = child.id();
    let mut stdout = child.stdout.take()?;
    // Stream chunks into a shared buffer so a chatty program never blocks on a full pipe AND a
    // detached grandchild holding stdout open after exit cannot lose already-written output.
    let buf = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let buf_bg = std::sync::Arc::clone(&buf);
    let (done_tx, done_rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match stdout.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let mut guard = buf_bg
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let room = (1usize << 20).saturating_sub(guard.len());
                    guard.extend_from_slice(&chunk[..n.min(room)]);
                    if guard.len() >= (1 << 20) {
                        break;
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = done_tx.send(());
    });
    let deadline = Instant::now() + within;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            Ok(Some(_)) => {
                kill_group(pid);
                return None;
            }
            _ => {
                stop(&mut child);
                return None;
            }
        }
    }
    let drain_wait = deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(100));
    if done_rx.recv_timeout(drain_wait).is_err() {
        kill_group(pid);
    }
    let bytes = std::mem::take(
        &mut *buf
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests;
