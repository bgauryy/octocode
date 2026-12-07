//! Committing a staged package and uninstalling one, without ever leaving a plugin half-replaced.
//!
//! Every change to `<plugins_dir>/<id>` holds that plugin's update lock (`.<id>.lock`, an advisory
//! file lock the OS releases if the process dies). An update first builds the complete
//! replacement, receipt included, as `.<id>.new` beside the destination (same filesystem), then
//! swaps by rename: the installed folder becomes `.<id>.old`, `.<id>.new` becomes `<id>`, and
//! `.<id>.old` is removed. A failed step restores `.<id>.old`. A swap that a crash interrupted
//! is finished by [`recover_interrupted_updates`] on the next discovery: `.<id>.old` without
//! `<id>` is restored, `.<id>.old` beside `<id>` is removed, and `.<id>.new` is always removed.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};

use super::archive::copy_dir_contained;
use super::{InstallReceipt, PackageSource, StagedInstall};
use crate::manifest::is_valid_plugin_id;
use crate::sig::TrustTier;

const LOCK: &str = "lock";
const NEW: &str = "new";
const OLD: &str = "old";

/// `<plugins_dir>/.<id>.<suffix>`: a side path no plugin folder can take (ids have no dots).
pub(super) fn side_path(plugins_dir: &Path, id: &str, suffix: &str) -> PathBuf {
    plugins_dir.join(format!(".{id}.{suffix}"))
}

/// The update lock of one plugin; released on drop.
struct UpdateLock(File);

impl UpdateLock {
    fn open(plugins_dir: &Path, id: &str) -> Result<File> {
        let path = side_path(plugins_dir, id, LOCK);
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .with_context(|| format!("could not open the update lock {}", path.display()))
    }

    /// Waits for the lock: updates of one plugin run one at a time.
    fn acquire(plugins_dir: &Path, id: &str) -> Result<Self> {
        let file = Self::open(plugins_dir, id)?;
        file.lock()
            .with_context(|| format!("could not lock plugin `{id}` for an update"))?;
        Ok(Self(file))
    }

    /// The lock if no update of this plugin runs now, `None` if one does.
    fn try_acquire(plugins_dir: &Path, id: &str) -> Result<Option<Self>> {
        let file = Self::open(plugins_dir, id)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(err)) => {
                Err(err).with_context(|| format!("could not lock plugin `{id}`"))
            }
        }
    }
}

impl Drop for UpdateLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn present(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Removes a file, link or folder at `path`; a missing path is not an error.
fn remove_path(path: &Path) -> Result<()> {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Ok(());
    };
    if meta.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
    .with_context(|| format!("could not remove {}", path.display()))
}

impl StagedInstall {
    /// Commits the staged package into `<plugins_dir>/<id>` with its `.install.toml` receipt.
    /// On error the previously installed version (if any) is still in place.
    pub fn commit(self, plugins_dir: &Path) -> Result<(PathBuf, InstallReceipt)> {
        std::fs::create_dir_all(plugins_dir)
            .with_context(|| format!("could not create {}", plugins_dir.display()))?;
        let id = self.manifest.id.clone();
        let result = UpdateLock::acquire(plugins_dir, &id).and_then(|_lock| {
            recover_locked(plugins_dir, &id)?;
            let fresh = side_path(plugins_dir, &id, NEW);
            let receipt = self.receipt();
            let swapped = self
                .prepare(&fresh, &receipt)
                .and_then(|()| swap_in(plugins_dir, &id, &fresh));
            if swapped.is_err() {
                let _ = remove_path(&fresh);
            }
            swapped.map(|dest| (dest, receipt))
        });
        let _ = std::fs::remove_dir_all(&self.staging_dir);
        result
    }

    pub fn discard(self) {
        let _ = std::fs::remove_dir_all(&self.staging_dir);
    }

    fn receipt(&self) -> InstallReceipt {
        InstallReceipt {
            id: self.manifest.id.clone(),
            version: self.manifest.version.clone(),
            source: self.source.display_label(),
            package_sha256: self.package_sha256.clone(),
            manifest_sha256: self.manifest_sha256.clone(),
            trust: self.trust.clone(),
            dev_link: matches!(self.source, PackageSource::LocalDir { dev_link: true, .. }),
        }
    }

    /// Builds the complete replacement at `fresh`: a link to a `--dev` folder, or a copy of the
    /// verified package plus its receipt.
    fn prepare(&self, fresh: &Path, receipt: &InstallReceipt) -> Result<()> {
        if let PackageSource::LocalDir {
            path,
            dev_link: true,
        } = &self.source
        {
            let target = std::fs::canonicalize(path)
                .with_context(|| format!("could not resolve {}", path.display()))?;
            return create_dir_link(&target, fresh);
        }
        copy_dir_contained(&self.package_root, fresh)?;
        let receipt_path = fresh.join(".install.toml");
        std::fs::write(&receipt_path, toml_receipt(receipt))
            .with_context(|| format!("could not write {}", receipt_path.display()))
    }
}

/// Moves the complete replacement `fresh` to `<plugins_dir>/<id>`. The installed version is set
/// aside first and put back if the move fails.
pub(super) fn swap_in(plugins_dir: &Path, id: &str, fresh: &Path) -> Result<PathBuf> {
    let dest = plugins_dir.join(id);
    let backup = side_path(plugins_dir, id, OLD);
    let had_old = present(&dest);
    if had_old {
        std::fs::rename(&dest, &backup).with_context(|| {
            format!(
                "could not set {} aside as {}",
                dest.display(),
                backup.display()
            )
        })?;
    }
    if let Err(err) = std::fs::rename(fresh, &dest) {
        let failed = anyhow!(err).context(format!(
            "could not move {} to {}",
            fresh.display(),
            dest.display()
        ));
        if had_old && let Err(restore) = std::fs::rename(&backup, &dest) {
            return Err(failed.context(format!(
                "and could not restore the previous version from {} ({restore}); it is restored \
                 on the next start",
                backup.display()
            )));
        }
        return Err(failed);
    }
    if had_old {
        // The new version is in place; a backup left behind is removed by the next recovery.
        let _ = remove_path(&backup);
    }
    Ok(dest)
}

/// Finishes or rolls back an interrupted update of `id`. The caller holds its update lock.
fn recover_locked(plugins_dir: &Path, id: &str) -> Result<()> {
    remove_path(&side_path(plugins_dir, id, NEW))?;
    let backup = side_path(plugins_dir, id, OLD);
    if !present(&backup) {
        return Ok(());
    }
    let dest = plugins_dir.join(id);
    if present(&dest) {
        remove_path(&backup)
    } else {
        std::fs::rename(&backup, &dest).with_context(|| {
            format!(
                "could not restore {} from {}",
                dest.display(),
                backup.display()
            )
        })
    }
}

/// Recovers every plugin whose update a crash interrupted (see the module docs). Plugins being
/// updated right now are skipped. Returns the side path and error of each failed recovery.
pub fn recover_interrupted_updates(plugins_dir: &Path) -> Vec<(PathBuf, String)> {
    let mut ids: Vec<String> = std::fs::read_dir(plugins_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let rest = name.strip_prefix('.')?;
            let id = rest
                .strip_suffix(&format!(".{NEW}"))
                .or_else(|| rest.strip_suffix(&format!(".{OLD}")))?;
            is_valid_plugin_id(id).then(|| id.to_owned())
        })
        .collect();
    ids.sort();
    ids.dedup();
    ids.into_iter()
        .filter_map(|id| {
            let outcome = UpdateLock::try_acquire(plugins_dir, &id).and_then(|lock| match lock {
                Some(_lock) => recover_locked(plugins_dir, &id),
                None => Ok(()),
            });
            outcome
                .err()
                .map(|err| (side_path(plugins_dir, &id, OLD), format!("{err:#}")))
        })
        .collect()
}

fn toml_receipt(r: &InstallReceipt) -> String {
    let tier = match &r.trust {
        TrustTier::VerifiedOfficial { .. } => "verified_official",
        TrustTier::VerifiedAuthor { .. } => "verified_author",
        TrustTier::UnsignedLocalDev => "unsigned_local_dev",
    };
    let signer = r.trust.signer_pubkey().unwrap_or("");
    format!(
        "id = {:?}\nversion = {:?}\nsource = {:?}\npackage_sha256 = {:?}\nmanifest_sha256 = {:?}\ntrust_tier = {:?}\nsigner_pubkey = {:?}\ndev_link = {}\n",
        r.id, r.version, r.source, r.package_sha256, r.manifest_sha256, tier, signer, r.dev_link
    )
}

#[cfg(unix)]
fn create_dir_link(target: &Path, dest: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, dest).with_context(|| {
        format!(
            "could not symlink {} -> {}",
            dest.display(),
            target.display()
        )
    })
}

#[cfg(not(unix))]
fn create_dir_link(target: &Path, dest: &Path) -> Result<()> {
    copy_dir_contained(target, dest)
}

/// Uninstalls `<plugins_dir>/<id>`, moving its folder to `trash_dir` (if provided) or deleting it.
pub fn uninstall_plugin(plugins_dir: &Path, trash_dir: Option<&Path>, id: &str) -> Result<PathBuf> {
    if !is_valid_plugin_id(id) {
        bail!("invalid plugin id `{id}`");
    }
    let target = plugins_dir.join(id);
    if !plugins_dir.is_dir() {
        bail!("plugin `{id}` is not installed at {}", target.display());
    }
    let _lock = UpdateLock::acquire(plugins_dir, id)?;
    recover_locked(plugins_dir, id)?;
    let meta = std::fs::symlink_metadata(&target)
        .with_context(|| format!("plugin `{id}` is not installed at {}", target.display()))?;
    if meta.file_type().is_symlink() {
        std::fs::remove_file(&target)?;
        return Ok(target);
    }
    if let Some(trash) = trash_dir {
        std::fs::create_dir_all(trash)?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let moved = trash.join(format!("plugin-{id}-{nanos}"));
        if std::fs::rename(&target, &moved).is_ok() {
            return Ok(moved);
        }
    }
    std::fs::remove_dir_all(&target)?;
    Ok(target)
}
