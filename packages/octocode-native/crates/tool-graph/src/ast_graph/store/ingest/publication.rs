use super::super::super::graph::checkpoint;
use super::*;
use crate::ast_graph::durable;

pub(super) struct Staged {
    path: PathBuf,
}

const STAGE_MARKER: &str = ".octocode-graph-stage";
const STAGE_IDENTITY: &[u8] = b"octocode.graph.stage.v1\n";

/// A graph home that cannot be written: `fileAccessFailed` with the recovery
/// of a write, not a read's.
pub(super) fn write_failed(message: impl Into<String>) -> GraphOutput {
    let mut out = GraphOutput::error(ErrorCode::FileAccessFailed, message);
    octocode_runtime_base::response::result::set_hints(
        &mut out.value,
        [octocode_runtime_base::response::rows::WRITE_ACCESS_HINT],
    );
    out
}

pub(super) fn cleanup(
    home: &Path,
    paths: &PathPolicy,
    cancel: &dyn CancellationCheck,
) -> Result<(), GraphOutput> {
    let failed =
        |error: std::io::Error| write_failed(format!("cannot recover graph staging: {error}"));
    for entry in std::fs::read_dir(home).map_err(failed)? {
        cancel
            .check()
            .map_err(|error| GraphOutput::error(ErrorCode::Cancelled, error))?;
        let entry = entry.map_err(failed)?;
        let name = entry.file_name();
        let Some(nonce) = name
            .to_str()
            .and_then(|name| name.strip_prefix(".tmp-"))
            .and_then(|name| name.strip_suffix(".graph"))
        else {
            continue;
        };
        if nonce.len() != 32
            || !nonce.bytes().all(|byte| byte.is_ascii_hexdigit())
            || !entry.file_type().map_err(failed)?.is_dir()
        {
            continue;
        }
        let path = entry.path();
        let valid = paths
            .validate_output(&path)
            .map_err(|error| GraphOutput::error(error.shared_code(), error.message))?;
        if valid.canonical != path {
            continue;
        }
        let marker = path.join(STAGE_MARKER);
        if !std::fs::symlink_metadata(&marker).is_ok_and(|metadata| metadata.is_file()) {
            continue;
        }
        if octocode_tools_shared::source::read_bounded(&marker, STAGE_IDENTITY.len())
            .ok()
            .as_deref()
            != Some(STAGE_IDENTITY)
        {
            continue;
        }
        std::fs::remove_dir_all(path).map_err(failed)?;
        durable::sync_dir(home).map_err(failed)?;
    }
    Ok(())
}

impl Staged {
    pub(super) fn new(home: &Path) -> std::io::Result<Self> {
        octocode_io::atomic::create_private_dir_all(home)?;
        let path = octocode_io::atomic::unique_sibling(&home.join("tmp"), "graph")?;
        octocode_io::atomic::create_private_dir_all(&path)?;
        let staged = Self { path };
        // Mark and sync `STAGE_MARKER` so `STAGE_IDENTITY` bytes are durable
        // if a crash interrupts `graph.bin` writes; directory syncs stay
        // coalesced into `publish()` before rename.
        let marker_path = staged.path.join(STAGE_MARKER);
        let mut marker = octocode_io::atomic::create_new(&marker_path, 0o600)?;
        std::io::Write::write_all(&mut marker, STAGE_IDENTITY)?;
        durable::sync_file(&marker, &marker_path)?;
        Ok(staged)
    }

    pub(super) fn graph(&self) -> PathBuf {
        self.path.join(GRAPH_FILE)
    }

    /// Reverts keep their own chronological id, manifest and reader lease.
    /// Only the immutable payload may share storage. Check the link itself
    /// before replacing the staged file, under the same publication lock.
    pub(super) fn share_payload(
        &self,
        home: &Path,
        manifest: &mut Value,
        byte_limit: usize,
        cancel: &dyn CancellationCheck,
    ) -> bool {
        let Some(key) = manifest["sourceSet"].as_str() else {
            return false;
        };
        let candidates = snapshot_index(home);
        let Some((id, _)) = candidates.iter().rev().find(|(_, candidate)| {
            candidate.source_set.as_deref() == Some(key)
                && candidate.root.as_deref() == manifest["root"].as_str()
        }) else {
            return false;
        };
        let dir = home.join(id);
        let Some(prior) = shared_manifest(&dir) else {
            return false;
        };
        if prior["buildIdentity"] != manifest["buildIdentity"]
            || prior["inputs"] != manifest["inputs"]
        {
            return false;
        }
        let link = self.path.join(".retained");
        if std::fs::hard_link(dir.join(GRAPH_FILE), &link).is_err() {
            return false;
        }
        let verify = || {
            let metadata = std::fs::symlink_metadata(&link).ok()?;
            if !metadata.is_file()
                || metadata.len() > byte_limit as u64
                || prior["graph"]["bytes"].as_u64()? != metadata.len()
            {
                return None;
            }
            let mut retained =
                format::SnapshotReader::open(&link, prior["graph"]["sha256"].as_str()?, cancel)
                    .ok()?;
            let mut fresh = format::SnapshotReader::open(
                &self.graph(),
                manifest["graph"]["sha256"].as_str()?,
                cancel,
            )
            .ok()?;
            retained.same_evidence(&mut fresh, cancel).ok()
        };
        if verify() != Some(true) || std::fs::rename(&link, self.graph()).is_err() {
            let _ = std::fs::remove_file(link);
            return false;
        }
        manifest["graph"]["sha256"] = prior["graph"]["sha256"].clone();
        manifest["graph"]["bytes"] = prior["graph"]["bytes"].clone();
        true
    }

    pub(super) fn publish(
        &self,
        home: &Path,
        id: &str,
        manifest: &Value,
    ) -> std::io::Result<PathBuf> {
        // The staged graph was synced as it was written
        // (`write_for_publish`); a stage without one publishes nothing.
        if !std::fs::symlink_metadata(self.graph())?.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "staged graph is not a file",
            ));
        }
        let bytes = serde_json::to_vec_pretty(manifest).map_err(std::io::Error::other)?;
        // Write the manifest directly inside the private staging directory,
        // sync it, and sync the staging directory once to commit both
        // `graph.bin` and `manifest.json` before the atomic rename.
        let manifest_path = self.path.join(MANIFEST_FILE);
        let mut manifest_file = octocode_io::atomic::create_new(&manifest_path, 0o600)?;
        std::io::Write::write_all(&mut manifest_file, &bytes)?;
        durable::sync_file(&manifest_file, &manifest_path)?;
        durable::sync_dir(&self.path)?;
        let target = home.join(id);
        std::fs::rename(&self.path, &target)?;
        let committed = |error: std::io::Error| {
            std::io::Error::new(
                error.kind(),
                format!(
                    "snapshot {} is committed, but latest publication did not complete: {error}",
                    target.display()
                ),
            )
        };
        // Commit the renamed snapshot directory entry before `latest` points
        // at it; removing the stage marker from the already-published target
        // needs no extra `sync_dir(&target)` because `cleanup` never scans
        // published directories.
        durable::sync_dir(home).map_err(committed)?;
        std::fs::remove_file(target.join(STAGE_MARKER)).map_err(committed)?;
        // Syncs `latest` and then the home, the last commit point.
        durable::write(&home.join(LATEST_FILE), id.as_bytes()).map_err(committed)?;
        Ok(target)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The build lock with abandoned staging removed. Staging exists only under
/// this lock, so every stage [`cleanup`] finds is one a dead process left.
pub(super) fn lock(
    home: &Path,
    paths: &PathPolicy,
    cancel: &dyn CancellationCheck,
) -> Result<std::fs::File, GraphOutput> {
    let lock = super::super::build_lock::acquire(home, cancel, paths)?;
    cleanup(home, paths, cancel)?;
    Ok(lock)
}

/// Settles this build's extraction job as the scope's fact cache once the
/// snapshot `receipt` names is published, leaving any newer or still-held job
/// for the same scope alone.
pub(super) fn finish_checkpoint(
    options: &IngestOptions,
    home: &Path,
    built: &super::super::super::types::BuiltGraph,
    receipt: &Value,
) -> Result<(), GraphOutput> {
    if options.memory_only || octocode_io::memo::is_cache_bypassed() {
        return Ok(());
    }
    let generation = built
        .construction
        .checkpoint_generation
        .as_deref()
        .ok_or_else(|| {
            GraphOutput::error(
                ErrorCode::ExecutionFailed,
                "published build has no extraction job identity",
            )
        })?;
    let job = checkpoint::job_path(
        &home.join(".facts"),
        built.file_scope.as_deref().unwrap_or(&built.root),
    );
    if let Err(error) = checkpoint::settle(&job, generation) {
        return Err(GraphOutput::error(
            error.code,
            format!(
                "graph {} was published at {}, but its extraction checkpoint could not be settled: {}",
                receipt["graph"].as_str().unwrap_or_default(),
                receipt["dir"].as_str().unwrap_or_default(),
                error.message
            ),
        ));
    }
    Ok(())
}

/// Writes the snapshot under a temp dir, renames it into place and points
/// the latest marker at it.
#[cfg(test)]
pub(in crate::ast_graph::store) fn publish(
    home: &Path,
    id: &str,
    _stamp: &str,
    bytes: &[u8],
    manifest: &Value,
) -> std::io::Result<PathBuf> {
    let staged = Staged::new(home)?;
    durable::write(&staged.graph(), bytes)?;
    staged.publish(home, id, manifest)
}

#[cfg(test)]
mod tests;
