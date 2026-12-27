//! Cache maintenance is explicit and runs after this runtime drains.
use super::{RuntimeError, ToolRuntime};
use octocode_contract_types::ErrorCode;
use octocode_tool_graph::ast_graph::store;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheClearResult {
    pub removed: Vec<PathBuf>,
    /// The graph extraction jobs left whole because a running build holds
    /// them.
    pub in_use: Vec<PathBuf>,
    pub restart_mcp: bool,
}

impl CacheClearResult {
    /// The clear in words, saying when running builds kept it incomplete.
    pub fn summary(&self) -> String {
        let kept = match self.in_use.len() {
            0 => String::new(),
            1 => " The clear is not complete: 1 graph checkpoint is in use by a running build and was kept. Rerun cache clear after it ends.".into(),
            jobs => format!(" The clear is not complete: {jobs} graph checkpoints are in use by running builds and were kept. Rerun cache clear after they end."),
        };
        format!(
            "Removed {} cache directories.{kept} Clone checkouts and graph snapshots were kept. Restart separate MCP processes to discard their in-memory caches.",
            self.removed.len()
        )
    }
}

impl ToolRuntime {
    /// Clear runtime-owned in-memory caches and, outside unit-test processes,
    /// the shared engine memory budget.
    pub(super) fn invalidate_in_memory_caches(&self) {
        if let Some(store) = &self.local_index {
            store.reset();
        }
        self.clear_runtime_memory_stores();
        #[cfg(not(test))]
        octocode_engine::memory::MEMORY.clear();
    }

    /// Check `$OCTOCODE_HOME/cache/.cache-epoch` and flush in-memory caches
    /// when a sibling process ran `cache clear`.
    pub(super) fn sync_cache_epoch(&self) {
        if !octocode_runtime_base::config::is_persistent_storage_enabled(&self.config.resolved) {
            return;
        }
        let fallback_initial = self
            .local_index
            .as_ref()
            .map(|store| store.initial_cache_epoch());
        if self
            .maintenance
            .advance_cache_epoch(&self.config.home, fallback_initial)
        {
            self.invalidate_in_memory_caches();
        }
    }

    /// Drain and close this runtime, then remove its caches and advance
    /// `.cache-epoch` so live persistent servers drop their in-memory caches.
    /// Clones, published graphs, credentials and installed servers are outputs.
    pub async fn clear_caches(&self) -> Result<CacheClearResult, RuntimeError> {
        self.close().await;
        self.invalidate_in_memory_caches();
        let home = self.config.home.clone();
        let workspace = self.graph_workspace(None);
        let graph = store::graph_home(
            Some(&workspace),
            self.config
                .resolved
                .local
                .graph_home
                .as_deref()
                .map(Path::new),
        )
        .map_err(|message| RuntimeError::new(ErrorCode::WorkspaceRootInvalid, message))?;
        let home_for_epoch = home.clone();
        let ClearedDisk { removed, in_use } =
            tokio::task::spawn_blocking(move || clear_disk(&home, &workspace, &graph))
                .await
                .map_err(|error| RuntimeError::new(ErrorCode::ExecutionFailed, error.to_string()))?
                .map_err(|error| {
                    RuntimeError::new(ErrorCode::FileAccessFailed, error.to_string())
                })?;
        self.maintenance
            .record_cache_epoch(octocode_runtime_base::cache::read_cache_epoch(
                &home_for_epoch,
            ));
        Ok(CacheClearResult {
            removed,
            in_use,
            restart_mcp: true,
        })
    }
}

/// What [`clear_disk`] removed, and the graph jobs it left to their builds.
#[derive(Debug)]
struct ClearedDisk {
    removed: Vec<PathBuf>,
    in_use: Vec<PathBuf>,
}

/// `graph` is the snapshot home ([`store::graph_home`]); only its
/// extraction checkpoints no build holds ([`store::clear_jobs`]) and SCIP
/// index cache go, never a published snapshot.
fn clear_disk(home: &Path, workspace: &Path, graph: &Path) -> std::io::Result<ClearedDisk> {
    let clone_tmp = octocode_tool_github::gh_git::stage_root(home);
    let materialize_git = home.join("tmp").join("materialize-git");
    let materialize_parent = home.join("tmp").join("materialize");
    let epoch_file = octocode_runtime_base::cache::cache_epoch_path(home);
    let checkpoints = graph.join(".facts");
    let directories: Vec<_> = octocode_runtime_base::cache::Directory::ALL
        .into_iter()
        .map(|dir| dir.path(home))
        .chain([
            octocode_tool_github::gh_structure::materialize::materialize_root(home),
            octocode_tool_clasify::source_capture::url::capture_root(home),
            home.join("tmp").join("ratelimit"),
            home.join("tmp").join("tree"),
            home.join("tmp").join("tree-staging"),
            home.join("lsp-workspaces"),
            home.join("lsp").join("rustup-which.json"),
            octocode_lsp::scip_run::scip_cache_root(graph),
        ])
        .collect();
    for path in directories.iter().chain([
        &clone_tmp,
        &materialize_git,
        &materialize_parent,
        &epoch_file,
        &checkpoints,
    ]) {
        for parent in path
            .ancestors()
            .take_while(|parent| *parent != home && *parent != workspace && *parent != graph)
        {
            if std::fs::symlink_metadata(parent).is_ok_and(|meta| meta.file_type().is_symlink()) {
                return Err(std::io::Error::other(format!(
                    "refusing to clear through symlink {}",
                    parent.display()
                )));
            }
        }
    }
    // Advance `.cache-epoch` first so concurrent runtimes invalidate their
    // in-memory L1 memos even if a concurrent server recreates a directory
    // while deletion proceeds, then atomically rename each existing cache
    // directory to a sibling staging name before unlinking it recursively.
    let _ = octocode_runtime_base::cache::bump_cache_epoch(home)?;
    let store::ClearedJobs {
        mut removed,
        in_use,
    } = store::clear_jobs(&checkpoints)?;
    for path in directories {
        let metadata = match std::fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if metadata.is_dir() {
            match octocode_io::atomic::unique_sibling(&path, "trash")
                .and_then(|trash| std::fs::rename(&path, &trash).map(|()| trash))
            {
                Ok(trash) => std::fs::remove_dir_all(&trash)?,
                Err(_) => std::fs::remove_dir_all(&path)?,
            }
        } else {
            std::fs::remove_file(&path)?;
        }
        removed.push(path);
    }
    removed.extend(super::super::maintenance::sweep_dead_pid_stages(
        &clone_tmp,
        super::super::maintenance::clone_stage_pid,
        None,
    )?);
    removed.extend(super::super::maintenance::sweep_dead_pid_stages(
        &materialize_git,
        super::super::maintenance::materialize_git_pid,
        None,
    )?);
    super::super::maintenance::prune_empty_dirs(&materialize_parent);
    Ok(ClearedDisk { removed, in_use })
}

#[cfg(test)]
mod tests;
