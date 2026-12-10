//! The user's login-shell `PATH`, for a window started from the Dock, a desktop launcher or the
//! Start menu, whose own `PATH` lacks what the shell's startup files add (`brew shellenv`, nvm).
//!
//! Costly (an interactive login zsh took 1.5–2.3 s on a dev Mac, 2026-12-10), so it is never
//! read at startup: [`super::find_server`] asks for it only after every cheaper place missed, on
//! the background thread that is already resolving a server. It is read at most once per
//! process and kept on disk, keyed by the shell and the modification times of its startup
//! files, so a later launch reuses it without starting a shell.
//!
//! Skipped when the editor was started from a terminal (`SHLVL` set): its `PATH` already is the
//! shell's. On Windows the user and machine `Path` values are read back from the registry
//! instead (`reg query`), since a running program keeps the environment it started with.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use crate::process::run_bounded;

/// How long the shell may take to print its `PATH`.
const SHELL_BOUND: Duration = Duration::from_secs(5);
const START: &str = "__TINY_PATH_START__";
const END: &str = "__TINY_PATH_END__";

/// The shell's `PATH`, or `None` when it adds nothing, cannot be read, or the editor runs
/// inside a terminal. `cache_dir` holds the on-disk copy.
pub(crate) fn login_shell_path(cache_dir: &Path) -> Option<OsString> {
    READ.get_or_init(|| read(cache_dir)).clone()
}

/// The shell's `PATH` if a lookup already read it in this process; never reads it.
pub(crate) fn already_read() -> Option<OsString> {
    READ.get().cloned().flatten()
}

static READ: OnceLock<Option<OsString>> = OnceLock::new();

fn read(cache_dir: &Path) -> Option<OsString> {
    if std::env::var_os("SHLVL").is_some_and(|level| level != "0") {
        return None;
    }
    if cfg!(windows) {
        return registry_path();
    }
    let shell = PathBuf::from(std::env::var_os("SHELL")?);
    let home = std::env::home_dir()?;
    let key = cache_key(&shell, &home);
    let file = cache_dir.join("shell-path.json");
    if let Some(path) = cached(&file, &key) {
        return Some(path);
    }
    let path = run_shell(&shell, &home)?;
    store(&file, &key, &path);
    Some(path.into())
}

/// The shell plus the modification times of every startup file it may read: editing any of
/// them, or switching shells, reads the shell again.
fn cache_key(shell: &Path, home: &Path) -> String {
    let files = [
        ".zshenv",
        ".zprofile",
        ".zshrc",
        ".zlogin",
        ".bash_profile",
        ".bash_login",
        ".bashrc",
        ".profile",
        ".config/fish/config.fish",
    ];
    let stamp = |path: &Path| {
        std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos())
    };
    let stamps = files
        .iter()
        .map(|name| home.join(name))
        .chain(["/etc/paths", "/etc/zprofile", "/etc/profile"].map(PathBuf::from))
        .map(|path| stamp(&path).to_string());
    std::iter::once(shell.to_string_lossy().into_owned())
        .chain(stamps)
        .collect::<Vec<_>>()
        .join("|")
}

fn cached(file: &Path, key: &str) -> Option<OsString> {
    let text = std::fs::read_to_string(file).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    (value["key"] == key)
        .then(|| value["path"].as_str().map(OsString::from))
        .flatten()
}

fn store(file: &Path, key: &str, path: &str) {
    let Some(dir) = file.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let body = serde_json::json!({ "key": key, "path": path }).to_string();
    let staged = file.with_extension("tmp");
    if std::fs::write(&staged, body).is_ok() {
        let _ = std::fs::rename(&staged, file);
    }
}

/// `$SHELL -l -i -c` printing `PATH` between markers, so startup-file chatter is ignored.
/// Shells whose flags differ (csh, nushell) are not asked.
fn run_shell(shell: &Path, home: &Path) -> Option<String> {
    let name = shell.file_name()?.to_string_lossy().into_owned();
    if !matches!(
        name.as_str(),
        "zsh" | "bash" | "sh" | "dash" | "ksh" | "fish"
    ) {
        return None;
    }
    let script = format!("printf '%s%s%s' '{START}' \"$PATH\" '{END}'");
    let args = ["-l", "-i", "-c", script.as_str()].map(str::to_owned);
    let output = run_bounded(shell, &args, home, SHELL_BOUND)?;
    parse(&output)
}

fn parse(output: &str) -> Option<String> {
    let start = output.rfind(START)? + START.len();
    let end = output[start..].find(END)? + start;
    let path = output[start..end].trim();
    (!path.is_empty()).then(|| path.to_owned())
}

/// Windows: the user's and the machine's `Path` from the registry, `%VAR%` expanded.
fn registry_path() -> Option<OsString> {
    let reg = std::env::var_os("SystemRoot").map_or_else(
        || PathBuf::from("reg.exe"),
        |root| PathBuf::from(root).join("System32/reg.exe"),
    );
    let keys = [
        r"HKCU\Environment",
        r"HKLM\System\CurrentControlSet\Control\Session Manager\Environment",
    ];
    let neutral = std::env::temp_dir();
    let mut parts = Vec::new();
    for key in keys {
        let args = ["query", key, "/v", "Path"].map(str::to_owned);
        let Some(output) = run_bounded(&reg, &args, &neutral, SHELL_BOUND) else {
            continue;
        };
        parts.extend(registry_value(&output).map(|value| expand(&value)));
    }
    (!parts.is_empty()).then(|| parts.join(";").into())
}

/// The data of a `reg query` line `    Path    REG_EXPAND_SZ    C:\a;C:\b`.
fn registry_value(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        (words.next()?.eq_ignore_ascii_case("path")).then_some(())?;
        let kind = words.next().filter(|kind| kind.starts_with("REG_"))?;
        let data = line.find(kind)? + kind.len();
        Some(line[data..].trim().to_owned())
    })
}

/// Expands `%NAME%` from the process environment; unknown names stay as written.
fn expand(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(open) = rest.find('%') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('%') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let name = &after[..close];
        match std::env::var(name) {
            Ok(found) if !name.is_empty() => out.push_str(&found),
            _ => out.push_str(&rest[open..open + close + 2]),
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_is_read_between_markers_ignoring_startup_noise() {
        let noisy = format!("Welcome!\n{START}/a:/b{END}\nbye");
        assert_eq!(parse(&noisy).as_deref(), Some("/a:/b"));
        assert_eq!(parse("no markers"), None);
        assert_eq!(parse(&format!("{START}{END}")), None);
    }

    #[test]
    fn the_on_disk_copy_is_used_only_for_the_same_key() {
        let temp = tempfile::TempDir::new().unwrap();
        let file = temp.path().join("cache/shell-path.json");
        store(&file, "zsh|1", "/opt/homebrew/bin:/usr/bin");
        assert_eq!(
            cached(&file, "zsh|1"),
            Some("/opt/homebrew/bin:/usr/bin".into())
        );
        assert_eq!(cached(&file, "zsh|2"), None, "a startup file changed");
    }

    #[test]
    fn editing_a_startup_file_changes_the_key() {
        let temp = tempfile::TempDir::new().unwrap();
        let shell = Path::new("/bin/zsh");
        let before = cache_key(shell, temp.path());
        std::fs::write(temp.path().join(".zshrc"), "export PATH=/x:$PATH").unwrap();
        assert_ne!(before, cache_key(shell, temp.path()));
    }

    #[test]
    fn registry_lines_parse_and_expand() {
        let output = "\r\nHKEY_CURRENT_USER\\Environment\r\n    Path    REG_EXPAND_SZ    %NOPE_X%\\bin;C:\\Tools\r\n";
        let value = registry_value(output).unwrap();
        assert_eq!(value, r"%NOPE_X%\bin;C:\Tools");
        assert_eq!(
            expand(&value),
            r"%NOPE_X%\bin;C:\Tools",
            "unknown names stay"
        );
        assert_eq!(expand("50%"), "50%");
    }
}
