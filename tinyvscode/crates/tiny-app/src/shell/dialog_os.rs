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

fn apple_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

fn run_macos_osascript(
    purpose: PathPurpose,
    start_dir: &Path,
    default_name: Option<&str>,
) -> Option<PathBuf> {
    let loc = apple_escape(&start_dir.to_string_lossy());
    let script = match purpose {
        PathPurpose::OpenFolder
        | PathPurpose::OpenFolderNewWindow
        | PathPurpose::AddFolderToWorkspace => format!(
            "POSIX path of (choose folder with prompt \"Select Folder\" default location POSIX file \"{loc}\")"
        ),
        PathPurpose::OpenFileOrFolder | PathPurpose::OpenWorkspaceFile => format!(
            "POSIX path of (choose file with prompt \"Open File or Workspace\" default location POSIX file \"{loc}\")"
        ),
        PathPurpose::SaveAs | PathPurpose::SaveWorkspaceAs => {
            let name = apple_escape(default_name.unwrap_or("workspace.code-workspace"));
            format!(
                "POSIX path of (choose file name with prompt \"Save As\" default name \"{name}\" default location POSIX file \"{loc}\")"
            )
        }
    };
    let out = Command::new("osascript")
        .arg("-e")
        .arg(script)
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

fn run_windows_powershell(
    purpose: PathPurpose,
    start_dir: &Path,
    default_name: Option<&str>,
) -> Option<PathBuf> {
    let dir = start_dir.to_string_lossy().replace('\'', "''");
    let script = match purpose {
        PathPurpose::OpenFolder
        | PathPurpose::OpenFolderNewWindow
        | PathPurpose::AddFolderToWorkspace => format!(
            "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.SelectedPath = '{dir}'; if ($d.ShowDialog() -eq 'OK') {{ Write-Output $d.SelectedPath }}"
        ),
        PathPurpose::SaveAs | PathPurpose::SaveWorkspaceAs => {
            let name = default_name
                .unwrap_or("workspace.code-workspace")
                .replace('\'', "''");
            format!(
                "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.SaveFileDialog; $d.InitialDirectory = '{dir}'; $d.FileName = '{name}'; if ($d.ShowDialog() -eq 'OK') {{ Write-Output $d.FileName }}"
            )
        }
        PathPurpose::OpenFileOrFolder | PathPurpose::OpenWorkspaceFile => format!(
            "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.InitialDirectory = '{dir}'; if ($d.ShowDialog() -eq 'OK') {{ Write-Output $d.FileName }}"
        ),
    };
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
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
    cmd.arg(format!("--filename={}", start.display()));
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
