//! Native OS file, folder, and save-file dialogs run off the UI thread (`0` external crates,
//! `#![forbid(unsafe_code)]`) using platform system pickers (`osascript`, PowerShell, `zenity`).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;

use eframe::egui::Context;

use crate::app::Msg;
use crate::app::workspace::PathPurpose;

/// Opens a native OS dialog on a background thread and sends [`Msg::PickedPath`] when chosen.
pub(crate) fn spawn_os_picker(
    purpose: PathPurpose,
    start_dir: &Path,
    default_name: Option<&str>,
    tx: Sender<Msg>,
    ctx: Context,
) {
    let dir = if start_dir.is_dir() {
        start_dir.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    };
    let default_name = default_name.map(str::to_owned);
    let _ = std::thread::Builder::new()
        .name("os-picker".into())
        .spawn(move || {
            let picked = run_platform_picker(purpose, &dir, default_name.as_deref());
            if let Some(path) = picked {
                let _ = tx.send(Msg::PickedPath { purpose, path });
                ctx.request_repaint();
            }
        });
}

/// Blocking native dialog. Call only from a worker.
pub(crate) fn run_platform_picker(
    purpose: PathPurpose,
    start_dir: &Path,
    default_name: Option<&str>,
) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        run_macos_osascript(purpose, start_dir, default_name)
    } else if cfg!(target_os = "windows") {
        run_windows_powershell(purpose, start_dir, default_name)
    } else {
        run_linux_dialog(purpose, start_dir, default_name)
    }
}

/// An argument that can only be read as a path: a relative one is anchored at `./`, so it
/// never starts with `-`.
fn path_arg(path: &Path) -> String {
    let text = path.to_string_lossy();
    if path.is_absolute() {
        text.into_owned()
    } else {
        format!("./{text}")
    }
}

/// The macOS picker. Its script is a constant per purpose; the folder and the file name
/// reach it only as `argv` (the folder first: an absolute path ends the option list), so
/// nothing in them is ever read as `AppleScript`.
fn macos_picker(purpose: PathPurpose, start_dir: &Path, default_name: Option<&str>) -> Command {
    let pick = match purpose {
        PathPurpose::OpenFolder
        | PathPurpose::OpenFolderNewWindow
        | PathPurpose::AddFolderToWorkspace => {
            "return POSIX path of (choose folder with prompt \"Select Folder\" default location ((item 1 of argv) as POSIX file))"
        }
        PathPurpose::OpenFileOrFolder | PathPurpose::OpenWorkspaceFile => {
            "return POSIX path of (choose file with prompt \"Open File or Workspace\" default location ((item 1 of argv) as POSIX file))"
        }
        PathPurpose::SaveAs | PathPurpose::SaveWorkspaceAs => {
            "return POSIX path of (choose file name with prompt \"Save As\" default name (item 2 of argv) default location ((item 1 of argv) as POSIX file))"
        }
    };
    let mut command = Command::new("osascript");
    command.args(["-e", "on run argv", "-e", pick, "-e", "end run"]);
    command
        .arg(path_arg(start_dir))
        .arg(default_name.unwrap_or("workspace.code-workspace"));
    command
}

fn run_macos_osascript(
    purpose: PathPurpose,
    start_dir: &Path,
    default_name: Option<&str>,
) -> Option<PathBuf> {
    picked(macos_picker(purpose, start_dir, default_name))
}

/// The Windows picker. Its script is a constant per purpose; the folder and the file name
/// reach it only through the environment, so nothing in them is ever read as PowerShell.
fn windows_picker(purpose: PathPurpose, start_dir: &Path, default_name: Option<&str>) -> Command {
    const FORMS: &str = "Add-Type -AssemblyName System.Windows.Forms; ";
    let pick = match purpose {
        PathPurpose::OpenFolder
        | PathPurpose::OpenFolderNewWindow
        | PathPurpose::AddFolderToWorkspace => {
            "$d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.SelectedPath = $env:TINYEDITOR_PICK_DIR; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.SelectedPath }"
        }
        PathPurpose::SaveAs | PathPurpose::SaveWorkspaceAs => {
            "$d = New-Object System.Windows.Forms.SaveFileDialog; $d.InitialDirectory = $env:TINYEDITOR_PICK_DIR; $d.FileName = $env:TINYEDITOR_PICK_NAME; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }"
        }
        PathPurpose::OpenFileOrFolder | PathPurpose::OpenWorkspaceFile => {
            "$d = New-Object System.Windows.Forms.OpenFileDialog; $d.InitialDirectory = $env:TINYEDITOR_PICK_DIR; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }"
        }
    };
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-Command"]);
    command.arg(format!("{FORMS}{pick}"));
    command.env("TINYEDITOR_PICK_DIR", start_dir).env(
        "TINYEDITOR_PICK_NAME",
        default_name.unwrap_or("workspace.code-workspace"),
    );
    command
}

fn run_windows_powershell(
    purpose: PathPurpose,
    start_dir: &Path,
    default_name: Option<&str>,
) -> Option<PathBuf> {
    picked(windows_picker(purpose, start_dir, default_name))
}

/// Runs a picker and reads the path it printed; a cancelled pick is `None`.
fn picked(mut command: Command) -> Option<PathBuf> {
    let out = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let trimmed = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

fn run_linux_dialog(
    purpose: PathPurpose,
    start_dir: &Path,
    default_name: Option<&str>,
) -> Option<PathBuf> {
    let mut cmd = Command::new("zenity");
    cmd.arg("--file-selection");
    let start = match purpose {
        PathPurpose::SaveAs | PathPurpose::SaveWorkspaceAs => {
            cmd.arg("--save").arg("--confirm-overwrite");
            start_dir.join(default_name.unwrap_or("workspace.code-workspace"))
        }
        PathPurpose::OpenFolder
        | PathPurpose::OpenFolderNewWindow
        | PathPurpose::AddFolderToWorkspace => {
            cmd.arg("--directory");
            start_dir.to_path_buf()
        }
        PathPurpose::OpenFileOrFolder | PathPurpose::OpenWorkspaceFile => start_dir.to_path_buf(),
    };
    // One argument, no shell: `--filename=` and the path's own bytes, whatever they hold.
    let mut filename = std::ffi::OsString::from("--filename=");
    filename.push(start.as_os_str());
    cmd.arg(filename);
    let out = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let trimmed = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

#[cfg(test)]
mod injection_tests {
    use super::{PathPurpose, macos_picker, windows_picker};
    use std::path::Path;

    const HOSTILE: [&str; 4] = [
        "a\" & do shell script \"touch /tmp/x\" & \"",
        "’; Start-Process calc; ’",
        "'; Start-Process calc; '",
        "$(touch /tmp/x)",
    ];

    fn args(command: &std::process::Command) -> Vec<String> {
        command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn folder_and_file_names_reach_the_pickers_as_data_never_as_script() {
        let purposes = [
            PathPurpose::OpenFolder,
            PathPurpose::OpenFileOrFolder,
            PathPurpose::SaveAs,
        ];
        for purpose in purposes {
            let plain_mac = args(&macos_picker(purpose, Path::new("/plain"), Some("plain")));
            let plain_win = args(&windows_picker(purpose, Path::new("/plain"), Some("plain")));
            for text in HOSTILE {
                let dir = format!("/repo/{text}");
                let mac = args(&macos_picker(purpose, Path::new(&dir), Some(text)));
                assert_eq!(
                    mac[..6],
                    plain_mac[..6],
                    "the script is the same for any input"
                );
                assert_eq!(
                    mac[6..],
                    [dir.clone(), text.to_owned()],
                    "the text is argv only"
                );
                let win = windows_picker(purpose, Path::new(&dir), Some(text));
                assert_eq!(
                    args(&win),
                    plain_win,
                    "the -Command script never carries the text"
                );
                let envs: Vec<String> = win
                    .get_envs()
                    .filter_map(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
                    .collect();
                assert!(envs.contains(&dir) && envs.contains(&text.to_owned()));
            }
        }
        let relative = args(&macos_picker(
            PathPurpose::OpenFolder,
            Path::new("-e"),
            None,
        ));
        assert_eq!(
            relative[6], "./-e",
            "a relative folder is never read as an option"
        );
    }
}
