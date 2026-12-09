//! Filesystem layout and `sandbox.meta` persistence helpers for [`super::AgentSandbox`].

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};

use super::AgentSandbox;

pub(super) fn create_private_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)
        .with_context(|| format!("could not create {}", path.display()))?;
    set_private_mode(path);
    Ok(())
}

pub(super) fn lock_bucket(bucket: &Path) -> Result<std::fs::File> {
    create_private_dir(bucket)?;
    let lock_path = bucket.join(".lock");
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .with_context(|| format!("could not open {}", lock_path.display()))?;
    file.lock()
        .with_context(|| format!("could not lock {}", lock_path.display()))?;
    Ok(file)
}

pub(super) fn set_private_mode(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = path;
}

pub(super) fn sanitize_id(raw: &str) -> Result<String> {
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

pub(super) fn repo_bucket_dir(home: &Path, repo_root: &Path) -> PathBuf {
    let canon = repo_root
        .canonicalize()
        .unwrap_or_else(|_| repo_root.to_path_buf());
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in canon.to_string_lossy().as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    home.join("sandboxes").join(format!("{hash:016x}"))
}

pub(super) fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub(super) fn write_meta(path: &Path, sb: &AgentSandbox) -> Result<()> {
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

pub(super) fn read_bucket(bucket: &Path) -> Vec<AgentSandbox> {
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
