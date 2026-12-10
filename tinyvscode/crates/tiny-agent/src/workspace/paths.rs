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

/// `path` in canonical relative form: `.` and empty segments dropped and `\` read as `/`, after
/// [`check_relative`] refused `..`, absolute paths, NUL and `.git`. `.`, `./` and `""` give `""`,
/// which names the open folder itself; `./a/b` and `a/./b` give `a/b`.
pub fn normalize_relative(path: &str) -> Result<String> {
    if path.is_empty() {
        return Ok(String::new());
    }
    check_relative(path)?;
    Ok(path
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>()
        .join("/"))
}

/// Reads a bounded regular file below a workspace using the same no-follow directory handles as skills.
pub fn read_confined(root: &std::path::Path, relative: &std::path::Path) -> Result<Vec<u8>> {
    let path = relative
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("Invalid workspace path"))?;
    check_relative(path)?;
    crate::skills::confined::read(root, relative)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dot_segments_name_paths_inside_the_root_while_escapes_stay_refused() {
        for (raw, normal) in [
            (".", ""),
            ("./", ""),
            ("", ""),
            ("./a/b", "a/b"),
            ("a/./b", "a/b"),
            ("a//b/", "a/b"),
            (".\\a\\b.rs", "a/b.rs"),
            ("./.env", ".env"),
        ] {
            assert_eq!(normalize_relative(raw).unwrap(), normal, "{raw:?}");
        }
        for escape in ["../x", "./../x", "a/../../x", "/etc/passwd", "/", "C:/x", "./.git/config"] {
            assert!(normalize_relative(escape).is_err(), "{escape:?}");
        }
    }
}
