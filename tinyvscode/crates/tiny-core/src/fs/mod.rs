//! Creating, renaming and duplicating files of the open folder. Deleting is in
//! [`crate::editor::undo`], which keeps what it deletes so that it can be undone.
//!
//! Every function takes the folder's root and a path relative to it, and returns the path
//! it made (or removed). They read and write the disk, so call them off the UI thread.
//!
//! The rules, for every operation:
//!
//! - **Inside the root.** No `..`, no absolute path, no symbolic link on the way, and no
//!   `.git` component.
//! - **Never overwrite.** A target that exists is refused, also one that differs only by
//!   case on a disk that ignores case, unless it is the renamed file itself.

use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};

/// Why `name` cannot be the name of a file or folder, if it cannot: it must be one path
/// component.
/// Whether `name` names git's own folder. In any letter case: macOS and Windows volumes
/// usually ignore case, so `.GIT` there is the same folder as `.git`.
pub fn is_git_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .is_some_and(|name| name.eq_ignore_ascii_case(".git"))
}

pub fn name_problem(name: &str) -> Option<&'static str> {
    match name {
        "" => Some("Type a name"),
        "." | ".." => Some("“.” and “..” are not names"),
        _ if is_git_name(name.as_ref()) => Some("“.git” belongs to git"),
        _ if name.chars().any(std::path::is_separator) => {
            Some("A name cannot contain a path separator")
        }
        _ if name.contains('\0') => Some("A name cannot contain a NUL character"),
        _ => None,
    }
}

/// `relative` under `root`, when it stays inside: only plain components, none of them
/// `.git`, and no symbolic link among the folders on the way. The last component may be a
/// link: renaming or deleting one acts on the link itself.
/// `.` components (`./a`, `a/./b`) stay where they are and are skipped.
pub fn confined(root: &Path, relative: &Path) -> Result<PathBuf> {
    let shown = relative.display();
    let mut full = root.to_owned();
    let mut parts = relative
        .components()
        .filter(|part| *part != Component::CurDir)
        .peekable();
    if parts.peek().is_none() {
        bail!("the folder itself cannot be changed here");
    }
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            bail!("{shown} leaves the folder");
        };
        if is_git_name(name) {
            bail!("{shown} is inside .git, which belongs to git");
        }
        full.push(name);
        let is_last = parts.peek().is_none();
        if !is_last
            && full
                .symlink_metadata()
                .is_ok_and(|meta| meta.file_type().is_symlink())
        {
            bail!("{shown} goes through a symbolic link");
        }
    }
    Ok(full)
}

/// `full` relative to `root`, for the functions below. `None` when it is outside.
pub fn relative_to<'a>(root: &Path, full: &'a Path) -> Option<&'a Path> {
    full.strip_prefix(root)
        .ok()
        .filter(|rest| !rest.as_os_str().is_empty())
}

/// Whether two existing paths are one file (a name that differs only by case on a disk that
/// ignores case).
pub fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (a.symlink_metadata(), b.symlink_metadata()) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        a.parent() == b.parent()
            && a.file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
                == b.file_name()
                    .map(|name| name.to_string_lossy().to_lowercase())
    }
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// Creates an empty file. `relative` may name folders that do not exist yet (`dir/name`):
/// they are created.
pub fn create_file(root: &Path, relative: &Path) -> Result<PathBuf> {
    let full = confined(root, relative)?;
    for part in relative.components().filter(|part| *part != Component::CurDir) {
        if let Some(problem) = name_problem(&part.as_os_str().to_string_lossy()) {
            bail!("{problem}");
        }
    }
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("could not create {}", parent.display()))?;
    }
    std::fs::File::create_new(&full).map_err(|err| match err.kind() {
        std::io::ErrorKind::AlreadyExists => anyhow!("{} already exists", relative.display()),
        _ => anyhow!("could not create {}: {err}", relative.display()),
    })?;
    Ok(full)
}

/// Creates a folder named `name` in the folder `parent` (relative; empty for the root).
pub fn create_folder(root: &Path, parent: &Path, name: &str) -> Result<PathBuf> {
    if let Some(problem) = name_problem(name) {
        bail!("{problem}");
    }
    let relative = parent.join(name);
    let full = confined(root, &relative)?;
    if exists(&full) {
        bail!("{} already exists", relative.display());
    }
    std::fs::create_dir(&full)
        .with_context(|| format!("could not create {}", relative.display()))?;
    Ok(full)
}

/// Writes `bytes` as the content of the file `relative`, creating it and the folders it
/// names when they do not exist. The rules of [`confined`] hold, and the file itself may not
/// be a symbolic link or a folder: a write never lands outside the root. It is written as the
/// editor saves ([`crate::editor::files::write_file`]): a reader never sees half of it, and the file
/// keeps its permissions.
pub fn write_file(root: &Path, relative: &Path, bytes: &[u8]) -> Result<PathBuf> {
    save_content(root, relative, bytes, false)
}

/// A create-only write stages all bytes before publishing the name without replacement.
pub fn save_content(
    root: &Path,
    relative: &Path,
    bytes: &[u8],
    create_only: bool,
) -> Result<PathBuf> {
    let full = confined(root, relative)?;
    for part in relative.components().filter(|part| *part != Component::CurDir) {
        if let Some(problem) = name_problem(&part.as_os_str().to_string_lossy()) {
            bail!("{problem}");
        }
    }
    if let Ok(meta) = full.symlink_metadata() {
        if meta.file_type().is_symlink() {
            bail!("{} is a symbolic link", relative.display());
        }
        if meta.is_dir() {
            bail!("{} is a folder", relative.display());
        }
    }
    let parent = full.parent().context("the file has no folder")?;
    std::fs::create_dir_all(parent)
        .with_context(|| format!("could not create {}", parent.display()))?;
    // The editor's save: whole or not at all, and the file keeps its permissions.
    if create_only {
        use std::io::Write as _;
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            builder.permissions(std::fs::Permissions::from_mode(0o666));
        }
        let mut temp = builder.prefix(".tinyeditor-create-").tempfile_in(parent)?;
        temp.write_all(bytes)?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(&full)
            .with_context(|| format!("could not create {}", relative.display()))?;
    } else {
        save::write_file(&full, bytes)?;
    }
    Ok(full)
}

/// Gives the file or folder `from` the name `name`, in the same folder.
pub fn rename(root: &Path, from: &Path, name: &str) -> Result<PathBuf> {
    if let Some(problem) = name_problem(name) {
        bail!("{problem}");
    }
    let source = confined(root, from)?;
    if !exists(&source) {
        bail!("{} no longer exists", from.display());
    }
    let relative = from.with_file_name(name);
    let target = confined(root, &relative)?;
    if source == target {
        return Ok(target);
    }
    // On a disk that ignores case, `Name` "exists" when `name` does: that is this file.
    if exists(&target) && !same_file(&source, &target) {
        bail!("{} already exists", relative.display());
    }
    std::fs::rename(&source, &target)
        .with_context(|| format!("could not rename {}", from.display()))?;
    Ok(target)
}

/// The name of the `number`th copy of `name`: `a copy.rs`, then `a copy 2.rs`.
pub fn copy_name(name: &str, number: usize) -> String {
    // A leading dot is part of the name (`.env`), not the start of an extension.
    let split = name.rfind('.').filter(|at| *at > 0).unwrap_or(name.len());
    let (stem, extension) = name.split_at(split);
    match number {
        1 => format!("{stem} copy{extension}"),
        number => format!("{stem} copy {number}{extension}"),
    }
}

/// Copies the file `from` beside itself under the first free "copy" name.
pub fn duplicate(root: &Path, from: &Path) -> Result<PathBuf> {
    let source = confined(root, from)?;
    let meta = source
        .symlink_metadata()
        .with_context(|| format!("could not read {}", from.display()))?;
    if !meta.is_file() {
        bail!("{} is not a regular file", from.display());
    }
    let name = from
        .file_name()
        .context("the file has no name")?
        .to_string_lossy();
    let mut input = std::fs::File::open(&source)
        .with_context(|| format!("could not read {}", from.display()))?;
    for number in 1.. {
        let target = source.with_file_name(copy_name(&name, number));
        // `create_new` fails on a name that is taken, so a copy never lands on a file.
        let mut output = match std::fs::File::create_new(&target) {
            Ok(output) => output,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => bail!("could not create {}: {err}", target.display()),
        };
        let copied = std::io::copy(&mut input, &mut output)
            .and_then(|_| output.set_permissions(meta.permissions()));
        if let Err(err) = copied {
            drop(output);
            // The half-written copy is this function's own file.
            let _ = std::fs::remove_file(&target);
            bail!("could not copy {}: {err}", from.display());
        }
        return Ok(target);
    }
    unreachable!("the loop over copy numbers has no end")
}

/// How many files a folder holds, links not followed. For the question before a delete
/// that cannot be undone.
pub fn count_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => count_files(&entry.path()),
            _ => 1,
        })
        .sum()
}

pub mod conflict;
pub mod imports;
pub mod roots;
pub mod save;
mod transfer;
pub mod undo;
pub use roots::{ResolvedPath, RootEntry, WorkspaceRoots};
pub use transfer::{copy_into_dir, move_entry};

#[cfg(test)]
mod tests;
