//! The pure pre-check every tool path passes before it reaches the window.
//!
//! It looks only at the text of the path. The window still confines the path against its root
//! (symbolic links, new files, restricted mode) through the app's `fileops`.

use anyhow::{Result, bail};

/// Refuses a path that is empty, absolute, contains a NUL, a `..` component or a `.git` component
/// (in any letter case: macOS folders usually ignore case). Both `/` and `\` count as separators,
/// so a Windows-style `..\x` is refused too.
pub fn check_relative(path: &str) -> Result<()> {
    if path.is_empty() {
        bail!("the path is empty; give a path relative to the open folder");
    }
    if path.contains('\0') {
        bail!("the path contains a NUL character");
    }
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if path.starts_with(['/', '\\']) || drive || std::path::Path::new(path).is_absolute() {
        bail!("{path} is absolute; give a path relative to the open folder");
    }
    for part in path.split(['/', '\\']) {
        if part == ".." {
            bail!("{path} leaves the open folder through `..`");
        }
        if part.eq_ignore_ascii_case(".git") {
            bail!("{path} is inside `.git`, which no tool reads or writes");
        }
    }
    Ok(())
}
