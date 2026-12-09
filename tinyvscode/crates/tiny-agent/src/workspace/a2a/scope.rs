//! Pure-filesystem Git common-directory resolution so linked `git worktree` sandboxes share one
//! repository coordination scope (`A2AHub` and `RepoMemoryStore`) without spawning `git`.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_GIT_FILE_BYTES: u64 = 4_096;

/// Resolves `workspace` to its shared canonical repository root even when `workspace` is a
/// detached `git worktree` (whose `.git` file points into `<main_repo>/.git/worktrees/<slot>`).
#[must_use]
pub fn coordination_root(workspace: &Path) -> PathBuf {
    let canon = workspace
        .canonicalize()
        .unwrap_or_else(|_| workspace.to_path_buf());
    for ancestor in canon.ancestors() {
        let dot_git = ancestor.join(".git");
        let Ok(meta) = fs::symlink_metadata(&dot_git) else {
            continue;
        };
        if meta.is_dir() {
            return ancestor.to_path_buf();
        }
        if meta.is_file()
            && let Some(common) = resolve_gitfile_common_root(&dot_git, ancestor)
        {
            return common;
        }
    }
    canon
}

/// Short human-readable label distinguishing the main checkout (`"main"`) from a linked worktree.
#[must_use]
pub fn worktree_label(coord_root: &Path, workspace: &Path) -> String {
    let canon = workspace
        .canonicalize()
        .unwrap_or_else(|_| workspace.to_path_buf());
    if canon == coord_root {
        return "main".to_owned();
    }
    if let Ok(rel) = canon.strip_prefix(coord_root) {
        return format!("main/{}", rel.to_string_lossy().replace('\\', "/"));
    }
    // `AgentSandbox` layout: `.../<bucket>/<slot_id>/tree` -> surface `<slot_id>`.
    if canon.file_name().and_then(|s| s.to_str()) == Some("tree")
        && let Some(slot) = canon
            .parent()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
    {
        return format!("worktree:{slot}");
    }
    canon.file_name().and_then(|s| s.to_str()).map_or_else(
        || canon.to_string_lossy().into_owned(),
        |n| format!("worktree:{n}"),
    )
}

fn read_small_utf8(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_GIT_FILE_BYTES {
        return None;
    }
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_GIT_FILE_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

fn resolve_gitfile_common_root(dot_git: &Path, worktree_root: &Path) -> Option<PathBuf> {
    let raw = read_small_utf8(dot_git)?;
    let gitdir_raw = raw
        .lines()
        .find_map(|line| line.trim().strip_prefix("gitdir:"))?
        .trim();
    if gitdir_raw.is_empty() {
        return None;
    }
    let gitdir_joined = if Path::new(gitdir_raw).is_absolute() {
        PathBuf::from(gitdir_raw)
    } else {
        worktree_root.join(gitdir_raw)
    };
    let gitdir = gitdir_joined.canonicalize().ok()?;
    let common_dir = if let Some(commondir_raw) = read_small_utf8(&gitdir.join("commondir")) {
        let rel = commondir_raw.trim();
        if rel.is_empty() {
            gitdir.clone()
        } else if Path::new(rel).is_absolute() {
            PathBuf::from(rel).canonicalize().ok()?
        } else {
            gitdir.join(rel).canonicalize().ok()?
        }
    } else {
        gitdir
    };
    if !common_dir.join("HEAD").exists() {
        return None;
    }
    if common_dir.file_name().and_then(|s| s.to_str()) == Some(".git")
        && let Some(repo_root) = common_dir.parent()
    {
        return Some(repo_root.to_path_buf());
    }
    Some(common_dir)
}
