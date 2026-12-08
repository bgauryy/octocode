//! Ephemeral copy-on-write `AgentSandbox` (`git worktree` + `APFS` `cp -c` / Linux
//! `cp --reflink=always` zero-copy clone of heavy dependency folders, `PORT_BASE`, `TMPDIR`,
//! and `CARGO_TARGET_DIR` isolation).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};

use crate::Repo;
use crate::repo::process::{LOCAL_GIT_TIMEOUT, run_command_bounded};

/// Maximum simultaneous ephemeral sandboxes per repository.
pub const MAX_SANDBOXES_PER_REPO: usize = 4;
const MIN_FREE_SPACE_KIB: u64 = 2 * 1024 * 1024;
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
        check_free_disk_space(home)?;

        let bucket = repo_bucket_dir(home, &repo_root);
        create_private_dir(&bucket)?;
        let existing = read_bucket(&bucket);
        if existing.len() >= MAX_SANDBOXES_PER_REPO {
            bail!(
                "already at maximum active sandboxes ({MAX_SANDBOXES_PER_REPO}) for {}; remove one first",
                repo_root.display()
            );
        }
        let slot = (0..MAX_SANDBOXES_PER_REPO)
            .find(|s| existing.iter().all(|sb| sb.slot != *s))
            .unwrap_or(0);
        let now = now_unix_secs();
        let id = match label.filter(|s| !s.trim().is_empty()) {
            Some(raw) => sanitize_id(raw)?,
            None => format!("sb-{slot}-{now}"),
        };
        if existing.iter().any(|sb| sb.id == id) {
            bail!("sandbox `{id}` already exists");
        }

        let sb_dir = bucket.join(&id);
        let worktree_path = sb_dir.join("tree");
        let tmpdir = sb_dir.join("tmp");
        let cargo_target_dir = sb_dir.join("target");
        create_private_dir(&tmpdir)?;
        create_private_dir(&cargo_target_dir)?;

        if let Err(err) = git_worktree_add(&repo_root, &worktree_path) {
            let _ = std::fs::remove_dir_all(&sb_dir);
            return Err(err);
        }

        let cow_cloned = cow_clone_heavy_dirs(&repo_root, &worktree_path);
        let port_u16 = u16::try_from(slot).unwrap_or(0).saturating_mul(100);
        let sandbox = Self {
            id,
            slot,
            repo_root,
            worktree_path,
            tmpdir,
            cargo_target_dir,
            port_base: BASE_SANDBOX_PORT.saturating_add(port_u16),
            created_unix_secs: now,
            cow_cloned,
        };
        write_meta(&sb_dir.join("sandbox.meta"), &sandbox)?;
        Ok(sandbox)
    }

    /// Lists active sandboxes for the git repository containing `folder`.
    pub fn list(home: &Path, folder: &Path) -> Result<Vec<Self>> {
        let repo = Repo::discover_as(folder, true)?;
        let bucket = repo_bucket_dir(home, repo.root());
        let mut items = read_bucket(&bucket);
        items.sort_by(|a, b| a.slot.cmp(&b.slot).then_with(|| a.id.cmp(&b.id)));
        Ok(items)
    }

    /// Removes sandbox `id` (`git worktree remove --force` + `prune` + directory cleanup).
    pub fn remove(home: &Path, folder: &Path, id: &str) -> Result<()> {
        let clean_id = sanitize_id(id)?;
        let repo = Repo::discover_as(folder, true)?;
        let sb_dir = repo_bucket_dir(home, repo.root()).join(&clean_id);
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
        let now = now_unix_secs();
        let mut removed = 0usize;
        for bucket_entry in buckets.flatten() {
            for sb in read_bucket(&bucket_entry.path()) {
                if now.saturating_sub(sb.created_unix_secs) >= max_age.as_secs() {
                    let sb_dir = bucket_entry.path().join(&sb.id);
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

fn cow_clone_heavy_dirs(repo_root: &Path, worktree_path: &Path) -> Vec<String> {
    let mut cloned = Vec::new();
    for name in COW_HEAVY_DIRS {
        let src = repo_root.join(name);
        let dst = worktree_path.join(name);
        if !src.is_dir() || dst.exists() {
            continue;
        }
        if try_zero_copy_dir(&src, &dst) {
            cloned.push((*name).to_owned());
        } else {
            let _ = std::fs::remove_dir_all(&dst);
        }
    }
    cloned
}

fn try_zero_copy_dir(src: &Path, dst: &Path) -> bool {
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

fn check_free_disk_space(home: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        let probe = if home.exists() {
            home.to_path_buf()
        } else {
            home.parent()
                .unwrap_or_else(|| Path::new("/"))
                .to_path_buf()
        };
        let mut cmd = Command::new("df");
        cmd.arg("-Pk").arg(&probe);
        if let Ok(out) = run_command_bounded(cmd, None, Duration::from_secs(5))
            && out.status.success()
            && let Some(avail_kib) = String::from_utf8_lossy(&out.stdout)
                .lines()
                .nth(1)
                .and_then(|line| line.split_whitespace().nth(3))
                .and_then(|tok| tok.parse::<u64>().ok())
            && avail_kib < MIN_FREE_SPACE_KIB
        {
            bail!(
                "refusing to create sandbox: only {} MiB free on {} (need >= 2048 MiB)",
                avail_kib / 1024,
                probe.display()
            );
        }
    }
    #[cfg(not(unix))]
    let _ = home;
    Ok(())
}

fn create_private_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)
        .with_context(|| format!("could not create {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn sanitize_id(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 48 {
        bail!("sandbox id must be 1..=48 ASCII characters (`[a-zA-Z0-9_-]`)");
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("sandbox id `{trimmed}` may only contain `[a-zA-Z0-9_-]`");
    }
    Ok(trimmed.to_owned())
}

fn repo_bucket_dir(home: &Path, repo_root: &Path) -> PathBuf {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in repo_root.to_string_lossy().as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    home.join("sandboxes").join(format!("{hash:016x}"))
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn write_meta(path: &Path, sb: &AgentSandbox) -> Result<()> {
    let text = format!(
        "id={}\nslot={}\nrepo_root={}\nworktree_path={}\ntmpdir={}\ncargo_target_dir={}\nport_base={}\ncreated_unix_secs={}\ncow_cloned={}\n",
        sb.id,
        sb.slot,
        sb.repo_root.to_string_lossy(),
        sb.worktree_path.to_string_lossy(),
        sb.tmpdir.to_string_lossy(),
        sb.cargo_target_dir.to_string_lossy(),
        sb.port_base,
        sb.created_unix_secs,
        sb.cow_cloned.join(","),
    );
    std::fs::write(path, text).with_context(|| format!("could not write {}", path.display()))
}

fn read_bucket(bucket: &Path) -> Vec<AgentSandbox> {
    let Ok(entries) = std::fs::read_dir(bucket) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        let Some(sb) = parse_meta(&dir.join("sandbox.meta")) else {
            continue;
        };
        if sb.worktree_path.is_dir() {
            out.push(sb);
        } else {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
    out
}

fn parse_meta(path: &Path) -> Option<AgentSandbox> {
    let raw = std::fs::read_to_string(path).ok()?;
    let mut id = None;
    let mut slot = None;
    let mut repo_root = None;
    let mut worktree_path = None;
    let mut tmpdir = None;
    let mut cargo_target_dir = None;
    let mut port_base = None;
    let mut created_unix_secs = None;
    let mut cow_cloned = Vec::new();

    for line in raw.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k {
            "id" => id = Some(v.to_owned()),
            "slot" => slot = v.parse().ok(),
            "repo_root" => repo_root = Some(PathBuf::from(v)),
            "worktree_path" => worktree_path = Some(PathBuf::from(v)),
            "tmpdir" => tmpdir = Some(PathBuf::from(v)),
            "cargo_target_dir" => cargo_target_dir = Some(PathBuf::from(v)),
            "port_base" => port_base = v.parse().ok(),
            "created_unix_secs" => created_unix_secs = v.parse().ok(),
            "cow_cloned" if !v.is_empty() => {
                cow_cloned = v.split(',').map(str::to_owned).collect();
            }
            _ => {}
        }
    }

    Some(AgentSandbox {
        id: id?,
        slot: slot?,
        repo_root: repo_root?,
        worktree_path: worktree_path?,
        tmpdir: tmpdir?,
        cargo_target_dir: cargo_target_dir?,
        port_base: port_base?,
        created_unix_secs: created_unix_secs?,
        cow_cloned,
    })
}

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod tests;
