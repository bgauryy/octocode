//! The explicit cache clear of a graph home's extraction jobs, safe beside
//! running builds: past the retention budget a build's facts live only in its
//! job, so a job goes only under its own lock.
use super::*;
use std::io::{Error, ErrorKind};

/// What [`clear_jobs`] did.
#[derive(Debug, Default)]
pub struct ClearedJobs {
    pub removed: Vec<PathBuf>,
    /// The jobs left whole because a running build holds them.
    pub in_use: Vec<PathBuf>,
}

/// Removes everything under `base` (a graph home's `.facts`) but the jobs a
/// build holds. The jobs folder itself stays: a build creates it and then
/// opens its lock in it, and must find it there.
pub fn clear_jobs(base: &Path) -> std::io::Result<ClearedJobs> {
    let mut cleared = ClearedJobs::default();
    if std::fs::symlink_metadata(base).is_ok_and(|meta| !meta.is_dir()) {
        remove(base)?;
        cleared.removed.push(base.to_path_buf());
        return Ok(cleared);
    }
    let jobs_dir = state::jobs_dir(base);
    // What an interrupted clear moved aside lies here, beside the jobs folder.
    for (path, kind) in entries(base)? {
        if path != jobs_dir || !kind.is_dir() {
            remove(&path)?;
            cleared.removed.push(path);
        }
    }
    let mut jobs = BTreeSet::new();
    for (path, kind) in entries(&jobs_dir)? {
        match path.extension() {
            None if kind.is_dir() => {
                jobs.insert(path);
            }
            Some(extension) if extension == "lock" && kind.is_file() => {
                jobs.insert(path.with_extension(""));
            }
            _ => {
                remove(&path)?;
                cleared.removed.push(path);
            }
        }
    }
    for job in jobs {
        let lock_path = lock::job_lock_path(&job);
        let Some(held) = lock::try_job(&lock_path)? else {
            cleared.in_use.push(job);
            continue;
        };
        if job.is_dir() {
            // Gone in one step: a clear stopped midway leaves no half job a
            // build could open.
            let aside = octocode_io::atomic::unique_sibling(&jobs_dir, "trash")?;
            std::fs::rename(&job, &aside)?;
            remove(&aside)?;
            cleared.removed.push(job);
        }
        let _ = held.remove_held(&lock_path);
    }
    Ok(cleared)
}

/// The entries of `dir`, none when it does not exist; a link is itself, never
/// what it names.
fn entries(dir: &Path) -> std::io::Result<Vec<(PathBuf, std::fs::FileType)>> {
    match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .map(|entry| entry.and_then(|entry| Ok((entry.path(), entry.file_type()?))))
            .collect(),
        Err(error) => gone(error).map(|()| Vec::new()),
    }
}

/// Removes the file, link or whole folder at `path`; another clear may have
/// removed it first.
fn remove(path: &Path) -> std::io::Result<()> {
    let removed = std::fs::symlink_metadata(path).and_then(|meta| {
        if meta.is_dir() {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_file(path)
        }
    });
    removed.or_else(gone)
}

fn gone(error: Error) -> std::io::Result<()> {
    if error.kind() == ErrorKind::NotFound {
        Ok(())
    } else {
        Err(error)
    }
}
