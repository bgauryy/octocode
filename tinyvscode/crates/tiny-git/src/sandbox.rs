//! Ephemeral copy-on-write `AgentSandbox` (`git worktree` + `APFS` `cp -c` / Linux
//! `cp --reflink=always` zero-copy clone of heavy dependency folders and `target/`, Windows
//! `.pnpm-store` NTFS junctions, `PORT_BASE`, `TMPDIR`, and `CARGO_TARGET_DIR` isolation).

#[path = "sandbox_meta.rs"]
mod meta;
#[path = "sandbox_win.rs"]
mod sandbox_win;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};

use crate::Repo;
use crate::repo::process::{LOCAL_GIT_TIMEOUT, run_command_bounded};

/// Maximum simultaneous ephemeral sandboxes per repository.
pub const MAX_SANDBOXES_PER_REPO: usize = 4;
const MIN_FREE_SPACE_KIB: u64 = 2 * 1024 * 1024;
const MIN_FREE_SPACE_WITH_TARGET_KIB: u64 = 4 * 1024 * 1024;
const BASE_SANDBOX_PORT: u16 = 10_100;
const COW_HEAVY_DIRS: &[&str] = &["node_modules", ".venv", ".pnpm-store"];

/// Metadata and filesystem layout for one isolated coding-agent sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSandbox {
    pub id: String,
    pub slot: usize,
    pub repo_root: PathBuf,
    pub worktree_path: PathBuf,
    pub tmpdir: PathBuf,
    pub cargo_target_dir: PathBuf,
    pub port_base: u16,
    pub created_unix_secs: u64,
    pub cow_cloned: Vec<String>,
}

impl AgentSandbox {
    /// Creates an isolated detached `git worktree` at `HEAD` under `<home>/sandboxes/<hash>/<id>/`.
    pub fn create(home: &Path, folder: &Path, label: Option<&str>) -> Result<Self> {
        let repo = Repo::discover_as(folder, true)?;
        if !repo.has_head() {
            bail!("repository has no commits yet (`HEAD` is unborn)");
        }
        let repo_root = repo.root().to_path_buf();
        check_free_disk_space(home, repo_root.join("target").is_dir())?;

        let bucket = meta::repo_bucket_dir(home, &repo_root);
        let _bucket_lock = meta::lock_bucket(&bucket)?;
        let existing = meta::read_bucket(&bucket);
        if existing.len() >= MAX_SANDBOXES_PER_REPO {
            bail!(
                "already at maximum active sandboxes ({MAX_SANDBOXES_PER_REPO}) for {}; remove one first",
                repo_root.display()
            );
        }
        let slot = (0..MAX_SANDBOXES_PER_REPO)
            .find(|s| existing.iter().all(|sb| sb.slot != *s))
            .unwrap_or(0);
        let now = meta::now_unix_secs();
        let id = match label.filter(|s| !s.trim().is_empty()) {
            Some(raw) => meta::sanitize_id(raw)?,
            None => format!("sb-{slot}-{now}"),
        };
        if existing.iter().any(|sb| sb.id == id) {
            bail!("sandbox `{id}` already exists");
        }

        let sb_dir = bucket.join(&id);
        let worktree_path = sb_dir.join("tree");
        let tmpdir = sb_dir.join("tmp");
        let cargo_target_dir = sb_dir.join("target");
        meta::create_private_dir(&sb_dir)?;
        meta::create_private_dir(&tmpdir)?;

        if let Err(err) = git_worktree_add(&repo_root, &worktree_path) {
            let _ = std::fs::remove_dir_all(&sb_dir);
            return Err(err);
        }

        let mut cow_cloned = cow_clone_heavy_dirs(&repo_root, &worktree_path);
        match prepare_cargo_target_dir(&repo_root, &cargo_target_dir) {
            Ok(true) => cow_cloned.push("target".to_owned()),
            Ok(false) => {}
            Err(err) => {
                let _ = detach_and_delete(&repo_root, &sb_dir);
                return Err(err);
            }
        }

        let port_u16 = u16::try_from(slot).unwrap_or(0).saturating_mul(100);
        let sandbox = Self {
            id,
            slot,
            repo_root: repo_root.clone(),
            worktree_path,
            tmpdir,
            cargo_target_dir,
            port_base: BASE_SANDBOX_PORT.saturating_add(port_u16),
            created_unix_secs: now,
            cow_cloned,
        };
        if let Err(err) = meta::write_meta(&sb_dir.join("sandbox.meta"), &sandbox) {
            let _ = detach_and_delete(&repo_root, &sb_dir);
            return Err(err);
        }
        Ok(sandbox)
    }

    /// Lists active sandboxes for the git repository containing `folder`.
    pub fn list(home: &Path, folder: &Path) -> Result<Vec<Self>> {
        let repo = Repo::discover_as(folder, true)?;
        let bucket = meta::repo_bucket_dir(home, repo.root());
        let mut items = meta::read_bucket(&bucket);
        items.sort_by(|a, b| a.slot.cmp(&b.slot).then_with(|| a.id.cmp(&b.id)));
        Ok(items)
    }

    /// Removes sandbox `id` (`git worktree remove --force` + `prune` + directory cleanup).
    pub fn remove(home: &Path, folder: &Path, id: &str) -> Result<()> {
        let clean_id = meta::sanitize_id(id)?;
        let repo = Repo::discover_as(folder, true)?;
        let bucket = meta::repo_bucket_dir(home, repo.root());
        let _bucket_lock = meta::lock_bucket(&bucket)?;
        let sb_dir = bucket.join(&clean_id);
        if !sb_dir.exists() {
            bail!(
                "no sandbox `{clean_id}` found for {}",
                repo.root().display()
            );
        }
        detach_and_delete(repo.root(), &sb_dir)
    }

    /// Sweeps sandboxes under `<home>/sandboxes` older than `max_age`. Returns count removed.
    pub fn sweep_stale(home: &Path, max_age: Duration) -> usize {
        let root_dir = home.join("sandboxes");
        let Ok(buckets) = std::fs::read_dir(&root_dir) else {
            return 0;
        };
        let now = meta::now_unix_secs();
        let mut removed = 0usize;
        for bucket_entry in buckets.flatten() {
            for sb in meta::read_bucket(&bucket_entry.path()) {
                if now.saturating_sub(sb.created_unix_secs) >= max_age.as_secs() {
                    let sb_dir = bucket_entry.path().join(&sb.id);
                    // An agent's unsaved work is never swept: only clean, fully merged trees go.
                    if holds_work(&sb_dir.join("tree"), &sb.cow_cloned) {
                        continue;
                    }
                    if detach_and_delete(&sb.repo_root, &sb_dir).is_ok() {
                        removed += 1;
                    }
                }
            }
        }
        removed
    }

    /// Isolated environment variables (`PORT_BASE`, `TMPDIR`, `CARGO_TARGET_DIR`) for child runs.
    pub fn env_vars(&self) -> Vec<(&'static str, String)> {
        vec![
            ("PORT_BASE", self.port_base.to_string()),
            ("TMPDIR", self.tmpdir.to_string_lossy().into_owned()),
            (
                "CARGO_TARGET_DIR",
                self.cargo_target_dir.to_string_lossy().into_owned(),
            ),
        ]
    }
}

fn git_worktree_add(repo_root: &Path, dest: &Path) -> Result<()> {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(repo_root)
        .args(["worktree", "add", "--detach"])
        .arg(dest)
        .arg("HEAD");
    let out = run_command_bounded(cmd, None, LOCAL_GIT_TIMEOUT)?;
    if !out.status.success() {
        bail!(
            "git worktree add failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Whether the worktree at `tree` holds work only it has: uncommitted changes (besides the
/// `cloned` dependency folders the sandbox copied in), or commits no branch, tag or remote
/// contains. Anything git cannot answer counts as work.
fn holds_work(tree: &Path, cloned: &[String]) -> bool {
    if !tree.exists() {
        return false;
    }
    let ask = |args: &[&str]| {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(tree).args(args);
        run_command_bounded(cmd, None, LOCAL_GIT_TIMEOUT)
            .ok()
            .filter(|out| out.status.success())
            .map(|out| out.stdout)
    };
    let excluded: Vec<String> = cloned
        .iter()
        .map(|name| format!(":(exclude){name}"))
        .collect();
    let mut status = vec!["status", "--porcelain", "--", "."];
    status.extend(excluded.iter().map(String::as_str));
    let dirty = ask(&status).is_none_or(|out| !out.is_empty());
    let unmerged = ask(&[
        "rev-list",
        "HEAD",
        "--not",
        "--branches",
        "--tags",
        "--remotes",
    ])
    .is_none_or(|out| !out.is_empty());
    dirty || unmerged
}

fn detach_and_delete(repo_root: &Path, sb_dir: &Path) -> Result<()> {
    let tree = sb_dir.join("tree");
    if tree.exists() && repo_root.exists() {
        let mut rm = Command::new("git");
        rm.arg("-C")
            .arg(repo_root)
            .args(["worktree", "remove", "--force"])
            .arg(&tree);
        let _ = run_command_bounded(rm, None, LOCAL_GIT_TIMEOUT);

        let mut prune = Command::new("git");
        prune.arg("-C").arg(repo_root).args(["worktree", "prune"]);
        let _ = run_command_bounded(prune, None, LOCAL_GIT_TIMEOUT);
    }
    std::fs::remove_dir_all(sb_dir)
        .with_context(|| format!("could not remove sandbox {}", sb_dir.display()))
}

fn is_real_dir(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|meta| meta.file_type().is_dir())
}

fn cow_clone_heavy_dirs(repo_root: &Path, worktree_path: &Path) -> Vec<String> {
    let mut cloned = Vec::new();
    for name in COW_HEAVY_DIRS {
        let src = repo_root.join(name);
        let dst = worktree_path.join(name);
        if !is_real_dir(&src) || dst.exists() {
            continue;
        }
        if materialize_heavy_dir(name, &src, &dst) {
            cloned.push((*name).to_owned());
        } else {
            let _ = std::fs::remove_dir_all(&dst);
        }
    }
    cloned
}

fn materialize_heavy_dir(name: &str, src: &Path, dst: &Path) -> bool {
    #[cfg(target_os = "windows")]
    {
        sandbox_win::materialize_windows_dir(name, src, dst)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = name;
        try_cow_clone_dir(src, dst)
    }
}

/// Attempts a reflink-only `CoW` clone of `<repo_root>/target` into `cargo_target_dir`.
///
/// On failure (non-`CoW` filesystem or absent `target/`), removes any partial destination and creates
/// a fresh empty directory — never falling back to a byte-for-byte copy or NTFS junction.
fn prepare_cargo_target_dir(repo_root: &Path, cargo_target_dir: &Path) -> Result<bool> {
    prepare_cargo_target_dir_with(repo_root, cargo_target_dir, try_cow_clone_dir)
}

fn prepare_cargo_target_dir_with(
    repo_root: &Path,
    cargo_target_dir: &Path,
    clone_fn: impl FnOnce(&Path, &Path) -> bool,
) -> Result<bool> {
    let src_target = repo_root.join("target");
    if is_real_dir(&src_target) {
        if clone_fn(&src_target, cargo_target_dir) {
            meta::set_private_mode(cargo_target_dir);
            return Ok(true);
        }
        let _ = std::fs::remove_dir_all(cargo_target_dir);
        let _ = std::fs::remove_file(cargo_target_dir);
    }
    meta::create_private_dir(cargo_target_dir)?;
    Ok(false)
}

fn try_cow_clone_dir(src: &Path, dst: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("/bin/cp");
        cmd.args(["-c", "-R"]).arg(src).arg(dst);
        run_command_bounded(cmd, None, LOCAL_GIT_TIMEOUT).is_ok_and(|o| o.status.success())
    }
    #[cfg(target_os = "linux")]
    {
        let mut cmd = Command::new("cp");
        cmd.args(["--reflink=always", "-R"]).arg(src).arg(dst);
        run_command_bounded(cmd, None, LOCAL_GIT_TIMEOUT).is_ok_and(|o| o.status.success())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (src, dst);
        false
    }
}

const fn required_free_space_kib(has_target: bool) -> u64 {
    if has_target {
        MIN_FREE_SPACE_WITH_TARGET_KIB
    } else {
        MIN_FREE_SPACE_KIB
    }
}

fn check_free_space_kib(avail_kib: u64, has_target: bool, probe: &Path) -> Result<()> {
    let required_kib = required_free_space_kib(has_target);
    if avail_kib < required_kib {
        bail!(
            "refusing to create sandbox: only {} MiB free on {} (need >= {} MiB)",
            avail_kib / 1024,
            probe.display(),
            required_kib / 1024,
        );
    }
    Ok(())
}

fn query_free_space_kib(probe: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        let mut cmd = Command::new("df");
        cmd.arg("-Pk").arg(probe);
        let out = run_command_bounded(cmd, None, Duration::from_secs(5)).ok()?;
        if !out.status.success() {
            return None;
        }
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .nth(1)
            .and_then(|line| line.split_whitespace().nth(3))
            .and_then(|tok| tok.parse::<u64>().ok())
    }
    #[cfg(target_os = "windows")]
    {
        sandbox_win::query_windows_free_space_kib(probe)
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        let _ = probe;
        None
    }
}

fn check_free_disk_space(home: &Path, has_target: bool) -> Result<()> {
    let probe = if home.exists() {
        home.to_path_buf()
    } else {
        home.parent()
            .unwrap_or_else(|| Path::new("/"))
            .to_path_buf()
    };
    if let Some(avail_kib) = query_free_space_kib(&probe) {
        check_free_space_kib(avail_kib, has_target, &probe)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod tests;
