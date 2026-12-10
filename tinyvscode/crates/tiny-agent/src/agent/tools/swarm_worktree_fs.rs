//! Confined filesystem operations (`read`, `search`, `edit`, `write`) and unified `git diff`
//! extraction for isolated `swarm` `mode: "worktree"` sandboxes.

use std::fmt::Write as _;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use crate::direct::permissions;
use crate::paths::normalize_relative;
use crate::window::{ABSENT_REVISION, check_revision, file_revision};

const MAX_READ_LINES: usize = 400;
const MAX_SEARCH_MATCHES: usize = 100;
const MAX_PATCH_BYTES: usize = 256 * 1024;
const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules", ".venv", ".pnpm-store"];

fn resolve_safe_wt_path(wt_root: &Path, rel: &str, allow_missing_leaf: bool) -> Result<PathBuf> {
    let normalized = normalize_relative(rel)?;
    let rel = normalized.as_str();
    let mut cur = wt_root.to_path_buf();
    let comps: Vec<_> = Path::new(rel).components().collect();
    for (idx, comp) in comps.iter().enumerate() {
        let Component::Normal(seg) = comp else {
            bail!("Invalid relative path `{rel}`");
        };
        cur.push(seg);
        let is_last = idx + 1 == comps.len();
        match fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => {
                bail!("Symlinks may not be traversed or overwritten (`{rel}`)")
            }
            Ok(_) => {}
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound && (allow_missing_leaf || !is_last) => {
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                bail!("File `{rel}` does not exist in worktree")
            }
            Err(e) => return Err(e).with_context(|| format!("Inspecting `{rel}`")),
        }
    }
    Ok(cur)
}

fn ensure_editable_path(
    wt_root: &Path,
    parent_perms: &Mutex<permissions::SessionPermissions>,
    rel: &str,
) -> Result<()> {
    ensure!(
        !permissions::is_sensitive_path(rel),
        "Sensitive or dotfile path `{rel}` cannot be modified by a swarm worktree worker"
    );
    let scope = permissions::PermissionScope::workspace_edit(&wt_root.to_string_lossy(), rel);
    let mut guard = parent_perms.lock().expect("session permissions mutex");
    if let permissions::PolicyVerdict::Deny(reason) = guard.evaluate(&scope) {
        bail!("{reason}");
    }
    let _ = &mut guard;
    Ok(())
}

pub(super) fn wt_read(wt_root: &Path, args: &Value) -> Result<Value> {
    let rel = args["path"].as_str().context("Missing `path`")?;
    let full = resolve_safe_wt_path(wt_root, rel, false)?;
    let bytes = fs::read(&full).with_context(|| format!("Reading `{rel}`"))?;
    let rev = file_revision(&bytes);
    let text = String::from_utf8(bytes).with_context(|| format!("`{rel}` is not UTF-8 text"))?;
    let start = args["line"]
        .as_u64()
        .map_or(1usize, |n| usize::try_from(n.max(1)).unwrap_or(usize::MAX));
    let limit = args["limit"].as_u64().map_or(120usize, |n| {
        usize::try_from(n)
            .unwrap_or(MAX_READ_LINES)
            .clamp(1, MAX_READ_LINES)
    });
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    let from = start.saturating_sub(1).min(total);
    let to = (from + limit).min(total);
    let mut numbered = String::new();
    for (i, l) in lines[from..to].iter().enumerate() {
        let _ = writeln!(numbered, "{:>6}|{l}", from + i + 1);
    }
    let next_line = (to < total).then_some(to + 1);
    let meta = json!({"path": rel, "revision": rev, "totalLines": total, "hasMore": to < total, "nextLine": next_line});
    Ok(
        json!({"content": [{"type": "text", "text": meta.to_string()}, {"type": "text", "text": numbered}]}),
    )
}

pub(super) fn wt_search(wt_root: &Path, args: &Value) -> Result<Value> {
    let needle = args["text"].as_str().context("Missing `text`")?;
    let sub = args.get("path").and_then(Value::as_str);
    let start_root = match sub {
        Some(p) => resolve_safe_wt_path(wt_root, p, false)?,
        None => wt_root.to_path_buf(),
    };
    let offset = args["offset"]
        .as_u64()
        .map_or(0usize, |n| usize::try_from(n).unwrap_or(usize::MAX));
    let limit = args["limit"].as_u64().map_or(40usize, |n| {
        usize::try_from(n)
            .unwrap_or(MAX_SEARCH_MATCHES)
            .clamp(1, MAX_SEARCH_MATCHES)
    });
    let mut hits = Vec::new();
    walk_search(wt_root, &start_root, needle, offset + limit + 1, &mut hits);
    let has_more = hits.len() > offset + limit;
    let page: Vec<Value> = hits.into_iter().skip(offset).take(limit).collect();
    let payload = json!({
        "matches": page,
        "hasMore": has_more,
        "nextOffset": has_more.then_some(offset + limit),
    });
    Ok(json!({"content": [{"type": "text", "text": payload.to_string()}]}))
}

fn walk_search(root: &Path, cur: &Path, needle: &str, cap: usize, out: &mut Vec<Value>) {
    if out.len() >= cap {
        return;
    }
    let Ok(meta) = fs::symlink_metadata(cur) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_file() {
        if let Ok(text) = fs::read_to_string(cur)
            && let Ok(rel) = cur.strip_prefix(root)
        {
            let rel_s = rel.to_string_lossy().replace('\\', "/");
            for (idx, line) in text.lines().enumerate() {
                if line.contains(needle) {
                    out.push(json!({"path": rel_s, "line": idx + 1, "preview": line}));
                    if out.len() >= cap {
                        break;
                    }
                }
            }
        }
        return;
    }
    let Ok(entries) = fs::read_dir(cur) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| SKIP_DIRS.contains(&n))
        {
            continue;
        }
        walk_search(root, &p, needle, cap, out);
        if out.len() >= cap {
            break;
        }
    }
}

pub(super) fn wt_edit(
    wt_root: &Path,
    parent_perms: &Mutex<permissions::SessionPermissions>,
    args: &Value,
) -> Result<Value> {
    let rel = args["path"].as_str().context("Missing `path`")?;
    ensure_editable_path(wt_root, parent_perms, rel)?;
    let old_text = args["oldText"].as_str().context("Missing `oldText`")?;
    let new_text = args["newText"].as_str().context("Missing `newText`")?;
    let exp = args["expectedRevision"]
        .as_str()
        .context("Missing `expectedRevision`")?;
    let full = resolve_safe_wt_path(wt_root, rel, false)?;
    let bytes = fs::read(&full).with_context(|| format!("Reading `{rel}`"))?;
    check_revision(&file_revision(&bytes), Some(exp), rel)?;
    let current = String::from_utf8(bytes).with_context(|| format!("`{rel}` is not UTF-8"))?;
    let count = current.matches(old_text).count();
    ensure!(
        count == 1,
        "`oldText` matched {count} times in `{rel}`; pass a unique excerpt"
    );
    let updated = current.replacen(old_text, new_text, 1);
    fs::write(&full, updated.as_bytes()).with_context(|| format!("Writing `{rel}`"))?;
    let new_rev = file_revision(updated.as_bytes());
    Ok(
        json!({"content": [{"type": "text", "text": json!({"path": rel, "revision": new_rev}).to_string()}]}),
    )
}

pub(super) fn wt_write(
    wt_root: &Path,
    parent_perms: &Mutex<permissions::SessionPermissions>,
    args: &Value,
) -> Result<Value> {
    let rel = args["path"].as_str().context("Missing `path`")?;
    ensure_editable_path(wt_root, parent_perms, rel)?;
    let content = args["content"].as_str().context("Missing `content`")?;
    let exp = args["expectedRevision"].as_str();
    let full = resolve_safe_wt_path(wt_root, rel, true)?;
    match fs::read(&full) {
        Ok(bytes) => {
            ensure!(
                exp != Some(ABSENT_REVISION),
                "`{rel}` already exists; read it first and pass its `expectedRevision` to overwrite"
            );
            check_revision(&file_revision(&bytes), exp, rel)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(r) = exp
                && r != ABSENT_REVISION
            {
                bail!("`{rel}` does not exist (`expectedRevision` `{r}` cannot match)");
            }
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent)?;
            }
        }
        Err(e) => return Err(e).with_context(|| format!("Inspecting `{rel}`")),
    }
    fs::write(&full, content.as_bytes()).with_context(|| format!("Writing `{rel}`"))?;
    let new_rev = file_revision(content.as_bytes());
    Ok(
        json!({"content": [{"type": "text", "text": json!({"path": rel, "revision": new_rev}).to_string()}]}),
    )
}

pub(super) fn capture_worktree_diff(
    tree: &Path,
    cow_cloned: &[String],
) -> Result<(Vec<String>, String)> {
    let status = Command::new("git")
        .args(["status", "--porcelain", "-z", "--untracked-files=all"])
        .current_dir(tree)
        .output()
        .context("Running git status in swarm worktree")?;
    let mut changed = Vec::new();
    let mut untracked = Vec::new();
    for entry in status.stdout.split(|&b| b == 0) {
        if entry.len() < 4 {
            continue;
        }
        let code = &entry[..2];
        let rel = String::from_utf8_lossy(&entry[3..]).into_owned();
        if cow_cloned
            .iter()
            .any(|c| rel == *c || rel.starts_with(&format!("{c}/")))
        {
            continue;
        }
        if code == b"??" {
            untracked.push(rel.clone());
        }
        changed.push(rel);
    }
    changed.sort();
    changed.dedup();
    if changed.is_empty() {
        return Ok((changed, String::new()));
    }
    if !untracked.is_empty() {
        let mut add_n = Command::new("git");
        add_n.args(["add", "-N", "--"]).args(&untracked);
        let _ = add_n.current_dir(tree).output();
    }
    let diff = Command::new("git")
        .args(["diff", "--no-ext-diff", "HEAD", "--"])
        .args(&changed)
        .current_dir(tree)
        .output()
        .context("Capturing git diff in swarm worktree")?;
    let mut patch = String::from_utf8_lossy(&diff.stdout).into_owned();
    if patch.len() > MAX_PATCH_BYTES {
        let end = patch.floor_char_boundary(MAX_PATCH_BYTES);
        patch.truncate(end);
        patch.push_str("\n... [worktree patch capped at 256 KiB]\n");
    }
    Ok((changed, patch))
}
