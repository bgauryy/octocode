use std::ffi::OsStr;
use std::path::Path;

use super::*;

#[test]
fn the_windows_tree_kill_names_the_system_taskkill_and_the_whole_tree() {
    let command = tree_kill(4242);
    let program = Path::new(command.get_program());
    assert_eq!(
        program.file_name(),
        Some(OsStr::new("taskkill.exe")),
        "{program:?}"
    );
    if let Some(root) = std::env::var_os("SystemRoot") {
        assert!(program.starts_with(root), "{program:?}");
    }
    let args: Vec<_> = command.get_args().collect();
    assert_eq!(args, ["/T", "/F", "/PID", "4242"]);
}

/// A server's helper survives only if the tree kill misses it: `cmd` starts `ping`, and
/// stopping `cmd` must end both. Runs on Windows only.
#[cfg(windows)]
#[test]
fn stopping_a_child_ends_its_descendants_on_windows() {
    let powershell = |script: &str| {
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .stdin(Stdio::null())
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
            .unwrap_or_default()
    };
    let mut command = Command::new("cmd");
    command
        .args(["/C", "ping -n 60 127.0.0.1 >NUL"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = own_group(&mut command).spawn().unwrap();
    let find_helper = format!(
        "(Get-CimInstance Win32_Process -Filter 'ParentProcessId={}').ProcessId",
        child.id()
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let helper = loop {
        if let Ok(pid) = powershell(&find_helper).parse::<u32>() {
            break pid;
        }
        assert!(Instant::now() < deadline, "cmd never started ping");
        std::thread::sleep(POLL);
    };
    stop(&mut child);
    let alive = format!("[bool](Get-Process -Id {helper} -ErrorAction SilentlyContinue)");
    let deadline = Instant::now() + Duration::from_secs(10);
    while powershell(&alive) == "True" && Instant::now() < deadline {
        std::thread::sleep(POLL);
    }
    assert_eq!(
        powershell(&alive),
        "False",
        "ping survived its parent's stop"
    );
}
