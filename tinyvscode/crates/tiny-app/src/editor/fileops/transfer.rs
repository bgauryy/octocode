//! Moving and copying files and folders across directories via drag-and-drop.
//!
//! Enforces the same confinement guarantees as [`super::confined`]:
//! - Destination always stays inside its owning workspace root (never `.git`, never through a
//!   symbolic link).
//! - A folder can never be moved or copied into itself or one of its own descendants.
//! - Existing files or folders are never overwritten (`move_entry` refuses collisions;
//!   `copy_into_dir` picks the first free `"copy"` name when a name is already taken).
//! - Recursive copies skip `.git` and symbolic links so external folder imports cannot traverse
//!   outside trees.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};

use super::{confined, copy_name, exists, name_problem, same_file};

fn resolve_dest_dir(dst_root: &Path, dst_dir_rel: &Path) -> Result<PathBuf> {
    let dir = if dst_dir_rel.as_os_str().is_empty() {
        dst_root.to_owned()
    } else {
        confined(dst_root, dst_dir_rel)?
    };
    let meta = dir
        .symlink_metadata()
        .with_context(|| format!("destination {} does not exist", dir.display()))?;
    if meta.file_type().is_symlink() {
        bail!("{} is a symbolic link", dir.display());
    }
    if !meta.is_dir() {
        bail!("{} is not a folder", dir.display());
    }
    Ok(dir)
}

/// Moves a file or folder (`src_rel` under `src_root`) into directory `dst_dir_rel` under
/// `dst_root` (`""` means `dst_root` itself). Returns the new full path.
pub fn move_entry(
    src_root: &Path,
    src_rel: &Path,
    dst_root: &Path,
    dst_dir_rel: &Path,
) -> Result<PathBuf> {
    let source = confined(src_root, src_rel)?;
    if !exists(&source) {
        bail!("{} no longer exists", src_rel.display());
    }
    let dest_dir = resolve_dest_dir(dst_root, dst_dir_rel)?;
    if same_file(&source, &dest_dir) || dest_dir.starts_with(&source) {
        bail!("cannot move {} into itself", src_rel.display());
    }
    if source.parent().is_some_and(|p| same_file(p, &dest_dir)) {
        bail!("{} is already in that folder", src_rel.display());
    }
    let raw_name = source
        .file_name()
        .context("source entry has no name")?
        .to_string_lossy()
        .into_owned();
    if let Some(problem) = name_problem(&raw_name) {
        bail!("{problem}");
    }
    let target_rel = if dst_dir_rel.as_os_str().is_empty() {
        PathBuf::from(&raw_name)
    } else {
        dst_dir_rel.join(&raw_name)
    };
    let target = confined(dst_root, &target_rel)?;
    if exists(&target) {
        bail!("{} already exists", target_rel.display());
    }
    match std::fs::rename(&source, &target) {
        Ok(()) => Ok(target),
        Err(err) if err.kind() == std::io::ErrorKind::CrossesDevices => {
            copy_tree_or_file(&source, &target)?;
            remove_source(&source)?;
            Ok(target)
        }
        Err(err) => Err(anyhow!("could not move {}: {err}", src_rel.display())),
    }
}

/// Copies a file or folder `source` (either inside a workspace or dropped from the OS) into
/// `dst_dir_rel` under `dst_root`. Picks the first free `"copy"` name if `source`'s basename is
/// already taken in `dest_dir`.
pub fn copy_into_dir(source: &Path, dst_root: &Path, dst_dir_rel: &Path) -> Result<PathBuf> {
    let meta = source
        .symlink_metadata()
        .with_context(|| format!("could not read {}", source.display()))?;
    if meta.file_type().is_symlink() {
        bail!(
            "{} is a symbolic link and cannot be copied",
            source.display()
        );
    }
    let dest_dir = resolve_dest_dir(dst_root, dst_dir_rel)?;
    if meta.is_dir() {
        let canon_src = source.canonicalize().unwrap_or_else(|_| source.to_owned());
        let canon_dst = dest_dir.canonicalize().unwrap_or_else(|_| dest_dir.clone());
        if same_file(&canon_src, &canon_dst) || canon_dst.starts_with(&canon_src) {
            bail!("cannot copy {} into itself", source.display());
        }
    }
    let base_name = source
        .file_name()
        .context("source entry has no name")?
        .to_string_lossy()
        .into_owned();
    if let Some(problem) = name_problem(&base_name) {
        bail!("{problem}");
    }
    let target = pick_free_target(dst_root, dst_dir_rel, &base_name)?;
    copy_tree_or_file(source, &target)?;
    Ok(target)
}

fn pick_free_target(dst_root: &Path, dst_dir_rel: &Path, base_name: &str) -> Result<PathBuf> {
    for attempt in 0usize.. {
        let candidate_name = if attempt == 0 {
            base_name.to_owned()
        } else {
            copy_name(base_name, attempt)
        };
        let rel = if dst_dir_rel.as_os_str().is_empty() {
            PathBuf::from(&candidate_name)
        } else {
            dst_dir_rel.join(&candidate_name)
        };
        let full = confined(dst_root, &rel)?;
        if !exists(&full) {
            return Ok(full);
        }
    }
    unreachable!("unbounded copy candidate counter")
}

fn copy_tree_or_file(source: &Path, target: &Path) -> Result<()> {
    let meta = source
        .symlink_metadata()
        .with_context(|| format!("could not read {}", source.display()))?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        std::fs::create_dir(target)
            .with_context(|| format!("could not create {}", target.display()))?;
        let entries = std::fs::read_dir(source)
            .with_context(|| format!("could not read {}", source.display()))?;
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" || name_problem(&name).is_some() {
                continue;
            }
            let ft = entry.file_type()?;
            if ft.is_symlink() {
                continue;
            }
            let child_target = target.join(&name);
            if let Err(err) = copy_tree_or_file(&entry.path(), &child_target) {
                let _ = std::fs::remove_dir_all(target);
                return Err(err);
            }
        }
        Ok(())
    } else if meta.is_file() {
        let mut input = std::fs::File::open(source)
            .with_context(|| format!("could not read {}", source.display()))?;
        let mut output = std::fs::File::create_new(target)
            .with_context(|| format!("could not create {}", target.display()))?;
        if let Err(err) = std::io::copy(&mut input, &mut output)
            .and_then(|_| output.set_permissions(meta.permissions()))
        {
            drop(output);
            let _ = std::fs::remove_file(target);
            bail!("could not copy {}: {err}", source.display());
        }
        Ok(())
    } else {
        bail!(
            "{} is neither a regular file nor a folder",
            source.display()
        );
    }
}

fn remove_source(source: &Path) -> Result<()> {
    let meta = source.symlink_metadata()?;
    if meta.is_dir() {
        std::fs::remove_dir_all(source)?;
    } else {
        std::fs::remove_file(source)?;
    }
    Ok(())
}
