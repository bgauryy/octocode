//! What a release install does to files: hash, mark executable, refuse escaping symlinks,
//! and read a download's size from `curl -sIL` headers.

use std::fmt::Write as _;
use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use super::{Failure, fail};

/// The last `Content-Length` of `curl -sIL` output (the final answer after redirects).
pub(super) fn content_length(headers: &[String]) -> Option<u64> {
    headers.iter().rev().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("content-length")
            .then(|| value.trim().parse().ok())?
    })
}

/// Lowercase hex SHA-256 of a file.
pub(super) fn sha256_of(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        }))
}

#[cfg_attr(
    not(unix),
    expect(
        clippy::unnecessary_wraps,
        reason = "only Unix can fail to set the mode"
    )
)]
pub(super) fn make_executable(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)?.permissions().mode();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | 0o755))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Refuses an unpacked release directory whose symlinks point outside `root` (absolute targets
/// or `..` traversal past `root`).
pub(super) fn verify_contained_tree(root: &Path) -> Result<(), Failure> {
    let canonical_root = root
        .canonicalize()
        .map_err(|err| fail(format!("could not inspect {}: {err}", root.display())))?;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir)
            .map_err(|err| fail(format!("could not read {}: {err}", dir.display())))?;
        for entry in entries {
            let entry = entry.map_err(|err| fail(err.to_string()))?;
            let path = entry.path();
            let kind = entry.file_type().map_err(|err| fail(err.to_string()))?;
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_symlink() {
                let target = std::fs::read_link(&path).map_err(|err| fail(err.to_string()))?;
                if target.is_absolute() || !stays_within_root(root, &path, &target) {
                    return Err(fail(format!(
                        "archive symlink `{}` points outside the install folder",
                        path.strip_prefix(root).unwrap_or(&path).display()
                    )));
                }
                if let Ok(resolved) = path.canonicalize()
                    && !resolved.starts_with(&canonical_root)
                {
                    return Err(fail(format!(
                        "archive symlink `{}` resolves outside the install folder",
                        path.strip_prefix(root).unwrap_or(&path).display()
                    )));
                }
            }
        }
    }
    Ok(())
}

fn stays_within_root(root: &Path, link_path: &Path, target: &Path) -> bool {
    let Ok(rel_link) = link_path.strip_prefix(root) else {
        return false;
    };
    let mut depth = rel_link
        .parent()
        .map_or(0usize, |parent| parent.components().count());
    for part in target.components() {
        match part {
            std::path::Component::Normal(_) => depth += 1,
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => match depth.checked_sub(1) {
                Some(next) => depth = next,
                None => return false,
            },
            std::path::Component::Prefix(_) | std::path::Component::RootDir => return false,
        }
    }
    true
}
