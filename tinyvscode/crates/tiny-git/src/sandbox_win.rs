//! Windows-specific disk-free probing and directory junction / `CoW` policy for
//! [`super::AgentSandbox`].

#[cfg(any(target_os = "windows", test))]
use std::path::Path;
#[cfg(target_os = "windows")]
use std::process::Command;
#[cfg(target_os = "windows")]
use std::time::Duration;

#[cfg(target_os = "windows")]
use crate::repo::process::{LOCAL_GIT_TIMEOUT, run_command_bounded};

/// Materialization policy for a heavy directory inside a Windows sandbox.
#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WindowsDirStrategy {
    /// Immutable content-addressed store (`.pnpm-store`): safe to alias via NTFS directory
    /// junction (`cmd /D /C mklink /J <dst> <src>`) when Dev Drive `CoW` is unavailable.
    CowOrJunction,
    /// Mutable directory (`target/`, `node_modules`, `.venv`): only zero-copy Dev Drive / `ReFS`
    /// `CoW` is allowed; never junction-alias mutable build outputs and never byte-copy.
    CowOnly,
}

/// Selects the Windows materialization strategy for `dir_name`.
#[cfg(any(target_os = "windows", test))]
pub(super) fn windows_dir_strategy(dir_name: &str) -> WindowsDirStrategy {
    match dir_name {
        ".pnpm-store" => WindowsDirStrategy::CowOrJunction,
        _ => WindowsDirStrategy::CowOnly,
    }
}

/// Parses free disk space in bytes from `fsutil volume diskfree <drive>` (standard or localized)
/// or PowerShell `[System.IO.DriveInfo]` stdout.
#[cfg(any(target_os = "windows", test))]
pub(super) fn parse_windows_diskfree_bytes(output: &str) -> Option<u64> {
    let lines: Vec<&str> = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }

    // PowerShell scalar output, e.g. `[System.IO.DriveInfo]::new('C').AvailableFreeSpace`.
    if lines.len() == 1 && !lines[0].contains(':') {
        return parse_integer_bytes(lines[0]);
    }

    let mut entries: Vec<(&str, u64)> = Vec::new();
    for line in lines {
        let Some((label, rest)) = line.split_once(':') else {
            continue;
        };
        let raw_num = rest.split('(').next().unwrap_or(rest).trim();
        if let Some(bytes) = parse_integer_bytes(raw_num) {
            entries.push((label.trim(), bytes));
        }
    }
    if entries.is_empty() {
        return None;
    }

    // Prefer explicit available / quota-free labels when present (English `fsutil` / PowerShell).
    for (label, bytes) in &entries {
        let lower = label.to_ascii_lowercase();
        if lower.contains("availablefreespace")
            || lower.contains("quota")
            || lower.contains("avail")
        {
            return Some(*bytes);
        }
    }

    // Localized `fsutil volume diskfree` always prints three lines in fixed order:
    // `[0]` total free bytes, `[1]` total volume bytes, `[2]` user quota available free bytes.
    if entries.len() >= 3 && entries[2].1 <= entries[1].1 {
        return Some(entries[2].1);
    }
    Some(entries[0].1)
}

/// Parses a non-negative byte integer with optional locale thousands separators (`,`, `.`, `'`,
/// `_`, ASCII space, NBSP, narrow NBSP) while rejecting decimals like `119.6` or non-numeric text.
#[cfg(any(target_os = "windows", test))]
fn parse_integer_bytes(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return trimmed.parse::<u64>().ok();
    }

    let is_sep = |c: char| matches!(c, ',' | '.' | '\'' | '_' | ' ' | '\u{00a0}' | '\u{202f}');
    let sep = trimmed.chars().find(|&c| !c.is_ascii_digit())?;
    if !is_sep(sep) {
        return None;
    }

    let mut digits = String::with_capacity(trimmed.len());
    for (idx, group) in trimmed.split(sep).enumerate() {
        let valid_len = if idx == 0 {
            (1..=3).contains(&group.len())
        } else {
            group.len() == 3
        };
        if !valid_len || !group.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        digits.push_str(group);
    }
    digits.parse::<u64>().ok()
}

/// Extracts a validated ASCII drive letter from a Windows path (`C:\...`, `D:/...`, `\\?\C:\...`).
#[cfg(any(target_os = "windows", test))]
pub(super) fn windows_drive_letter(path: &Path) -> Option<char> {
    let text = path.to_str()?;
    let stripped = text
        .strip_prefix(r"\\?\")
        .or_else(|| text.strip_prefix(r"//?/"))
        .unwrap_or(text);
    let mut chars = stripped.chars();
    let letter = chars.next()?;
    if letter.is_ascii_alphabetic() && chars.next() == Some(':') {
        Some(letter.to_ascii_uppercase())
    } else {
        None
    }
}

/// Validates that `src` and `dst` are UTF-8 paths free of `cmd.exe` metacharacters before passing
/// them to `cmd /D /C mklink /J`.
#[cfg(any(target_os = "windows", test))]
pub(super) fn validate_junction_paths(src: &Path, dst: &Path) -> bool {
    let check = |p: &Path| {
        let Some(s) = p.to_str() else {
            return false;
        };
        !s.is_empty()
            && !s.chars().any(|c| {
                matches!(
                    c,
                    '\r' | '\n' | '\0' | '"' | '&' | '|' | '<' | '>' | '^' | '%' | '!'
                )
            })
    };
    check(src) && check(dst)
}

/// Applies the Windows directory materialization policy using injectable `CoW` and junction
/// operations so unit tests on any OS verify policy selection and safety guards.
#[cfg(any(target_os = "windows", test))]
pub(super) fn materialize_windows_dir_with(
    dir_name: &str,
    src: &Path,
    dst: &Path,
    cow_fn: impl FnOnce(&Path, &Path) -> bool,
    junction_fn: impl FnOnce(&Path, &Path) -> bool,
) -> bool {
    if cow_fn(src, dst) {
        return true;
    }
    if windows_dir_strategy(dir_name) == WindowsDirStrategy::CowOrJunction
        && validate_junction_paths(src, dst)
    {
        return junction_fn(src, dst);
    }
    false
}

#[cfg(target_os = "windows")]
pub(super) fn query_windows_free_space_kib(probe: &Path) -> Option<u64> {
    let mut fsutil = Command::new("fsutil");
    fsutil.args(["volume", "diskfree"]).arg(probe);
    if let Ok(out) = run_command_bounded(fsutil, None, Duration::from_secs(5))
        && out.status.success()
        && let Some(bytes) = parse_windows_diskfree_bytes(&String::from_utf8_lossy(&out.stdout))
    {
        return Some(bytes / 1024);
    }

    let letter = windows_drive_letter(probe)?;
    let script = format!("[System.IO.DriveInfo]::new('{letter}').AvailableFreeSpace");
    let mut ps = Command::new("powershell");
    ps.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
    if let Ok(out) = run_command_bounded(ps, None, Duration::from_secs(5))
        && out.status.success()
        && let Some(bytes) = parse_windows_diskfree_bytes(&String::from_utf8_lossy(&out.stdout))
    {
        return Some(bytes / 1024);
    }
    None
}

#[cfg(target_os = "windows")]
fn try_windows_cow_clone_dir(_src: &Path, _dst: &Path) -> bool {
    // Safe zero-`unsafe` fail-closed policy: never fall back to byte-for-byte copying multi-GB
    // dependency or build directories on NTFS.
    false
}

#[cfg(target_os = "windows")]
fn create_directory_junction(src: &Path, dst: &Path) -> bool {
    if !validate_junction_paths(src, dst)
        || !super::is_real_dir(src)
        || dst.symlink_metadata().is_ok()
    {
        return false;
    }
    let mut cmd = Command::new("cmd");
    cmd.args(["/D", "/C", "mklink", "/J"]).arg(dst).arg(src);
    run_command_bounded(cmd, None, LOCAL_GIT_TIMEOUT).is_ok_and(|o| o.status.success())
}

#[cfg(target_os = "windows")]
pub(super) fn materialize_windows_dir(dir_name: &str, src: &Path, dst: &Path) -> bool {
    materialize_windows_dir_with(
        dir_name,
        src,
        dst,
        try_windows_cow_clone_dir,
        create_directory_junction,
    )
}
