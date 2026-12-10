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

pub(super) fn wt_search(
    wt_root: &Path,
    args: &Value,
    cancelled: &dyn Fn() -> bool,
) -> Result<Value> {
    ensure!(!cancelled(), "Turn cancelled");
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
    let wire_query = crate::window::SearchQuery {
        text: needle.to_owned(),
        path: sub.map(str::to_owned),
        include_globs: args["includeGlobs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        exclude_globs: args["excludeGlobs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        regex: args["regex"].as_bool().unwrap_or(false),
        whole_word: args["wholeWord"].as_bool().unwrap_or(false),
        match_case: args["matchCase"].as_bool().unwrap_or(false),
        result_mode: args["resultMode"].as_str().unwrap_or("matches").to_owned(),
    };
    let query = tiny_search::Query {
        text: needle.to_owned(),
        match_case: args["matchCase"].as_bool().unwrap_or(false),
        whole_word: args["wholeWord"].as_bool().unwrap_or(false),
        regex: args["regex"].as_bool().unwrap_or(false),
        exclude_globs: wire_query.engine_globs(&[])?,
    };
    let mut hits = Vec::new();
    let unread = if start_root.is_file() {
        let text = fs::read_to_string(&start_root)?;
        let (found, more) = tiny_search::search_text_bounded(&start_root, &text, &query)?;
        hits = found;
        more
    } else {
        let result = tiny_search::search(&start_root, &query, cancelled, &mut |batch| {
            hits.extend(batch);
        })?;
        for hit in &mut hits {
            hit.path = start_root.join(&hit.path);
        }
        result.more
    };
    ensure!(!cancelled(), "Turn cancelled");
    hits.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    let result = crate::window::SearchResult {
        matches: hits
            .into_iter()
            .map(|hit| crate::window::SearchMatch {
                path: hit
                    .path
                    .strip_prefix(wt_root)
                    .unwrap_or(&hit.path)
                    .to_string_lossy()
                    .into_owned(),
                line: hit.line as usize,
                text: hit.text,
            })
            .collect(),
        unread_beyond: unread,
        not_searched: Vec::new(),
    };
    let mut payload = crate::search::page_mode(&result, &wire_query.result_mode, offset, limit);
    payload["source"] = json!("sandbox_disk");
    Ok(json!({"content": [{"type": "text", "text": payload.to_string()}]}))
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
    ensure!(
        diff.status.success(),
        "git diff failed: {}",
        String::from_utf8_lossy(&diff.stderr)
    );
    let patch = String::from_utf8(diff.stdout).context("Worktree patch is not UTF-8")?;
    Ok((changed, patch))
}

/// Persist before the sandbox disappears. The parent can retrieve complete evidence via read.
pub(super) fn persist_patch(root: &Path, patch: &str, files: &[String]) -> Result<Value> {
    use sha2::{Digest as _, Sha256};
    use std::io::Write as _;
    let digest = hex::encode(Sha256::digest(patch.as_bytes()));
    let relative = format!(".octocode/tmp/swarm-artifacts/{digest}.patch");
    let target = resolve_safe_wt_path(root, &relative, true)?;
    let directory = target.parent().context("Patch artifact directory")?;
    fs::create_dir_all(directory)?;
    let mut temp = tempfile::NamedTempFile::new_in(directory)?;
    temp.write_all(patch.as_bytes())?;
    temp.as_file().sync_all()?;
    if let Err(error) = temp.persist_noclobber(&target) {
        ensure!(
            error.error.kind() == std::io::ErrorKind::AlreadyExists,
            "Save patch: {}",
            error.error
        );
        ensure!(
            fs::read(&target)? == patch.as_bytes(),
            "Patch artifact digest collision"
        );
    }
    Ok(
        json!({"path":relative,"sha256":digest,"bytes":patch.len(),"changedFiles":files,"next":{"action":"read","path":relative,"line":1,"limit":120}}),
    )
}

#[cfg(test)]
mod evidence_tests {
    use super::*;
    #[test]
    fn saved_patch_is_complete_and_search_uses_regex_case_and_filters() {
        let scratch = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-worker-evidence-tests");
        fs::create_dir_all(&scratch).unwrap();
        let root = tempfile::tempdir_in(scratch).unwrap();
        let patch = "+changed line\n".repeat(30_000);
        let artifact = persist_patch(root.path(), &patch, &["a.rs".into()]).unwrap();
        assert_eq!(
            fs::read_to_string(root.path().join(artifact["path"].as_str().unwrap())).unwrap(),
            patch
        );
        fs::write(root.path().join("a.rs"), "ALPHA12\nalpha13\n").unwrap();
        fs::write(root.path().join("b.txt"), "ALPHA12\n").unwrap();
        let result = wt_search(
            root.path(),
            &json!({"text":"ALPHA[0-9]+","regex":true,"matchCase":true,"includeGlobs":["*.rs"]}),
            &|| false,
        )
        .unwrap();
        let result: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(result["matches"].as_array().unwrap().len(), 1);
        assert_eq!(result["matches"][0]["path"], "a.rs");
    }
}
