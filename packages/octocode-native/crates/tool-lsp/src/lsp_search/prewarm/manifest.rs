//! Manifest prewarm: a local row (any local tool, a structureSearch listing
//! included) that names a project manifest starts that project's server, so
//! the agent's first look at a project starts it before any lspSearch call.
//!
//! The manifests are [`ProjectManifests`]: the built-in project markers
//! (`Cargo.toml`, `package.json`, `go.mod`, ...) and the `rootMarkers` of the
//! consulted `lsp-servers.json` entries, so any server, built-in or the
//! user's, starts from its own. A manifest under a dependency, build-output
//! or vendored directory ([`excluded_dir_names`]) names no project of the
//! user's. The file warmed is the first source file of the manifest's server
//! under its directory, found by the walk prewarm already uses, pruning the
//! same directories, so it never sits in `node_modules` or `target`; it is
//! planned as [`schedule`](super::schedule) plans a named file. Manifests
//! whose files resolve to one server (a Cargo workspace and its members)
//! start it once, one row starts at most [`MAX_PREWARM_KEYS`], and every
//! walk of one row shares the workspace walk's bounds.
use super::workspace::{WALK_BUDGET, WALK_ENTRIES};
use super::{LspExecutionConfig, MAX_PREWARM_KEYS, Planned, plan, start};
use octocode_engine::lsp::config::ProjectManifests;
use octocode_engine::lsp::pool::LspClientPool;
use octocode_runtime_base::policy::path::PathPolicy;
use serde_json::Value;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// Start, in the background, the servers of the project manifests a local
/// row names (see the module docs). Nothing waits: matching, walks and plans
/// run on a blocking worker, and each start is a
/// [`schedule`](super::schedule)-style warm.
pub fn schedule_manifests(
    handle: &tokio::runtime::Handle,
    pool: &Arc<LspClientPool>,
    paths: &PathPolicy,
    execution: &Arc<LspExecutionConfig>,
    query: &Value,
    data: &Value,
) {
    let named = named_paths(query, data);
    if named.is_empty() {
        return;
    }
    let (runner, pool, paths, execution) = (
        handle.clone(),
        Arc::clone(pool),
        paths.clone(),
        Arc::clone(execution),
    );
    drop(handle.spawn_blocking(move || {
        for planned in manifest_plans(&paths, &execution, &named) {
            start(&runner, pool.shared(), &execution, planned);
        }
    }));
}

/// Every path a local row names, as the row spells it: its search hits
/// (`files[].path`), a listing's entries (`{dir, files}` groups, or flat
/// entries named from the row's `root` when it states one), and the row's
/// and the query's own `path`. A listing entry's fields (`Cargo.toml (21, 2
/// lines)`) and a directory's `/` are no part of its name.
pub(super) fn named_paths(query: &Value, data: &Value) -> Vec<String> {
    let root = data.get("root").and_then(Value::as_str);
    let mut named = Vec::new();
    for item in data
        .get("files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        match item {
            Value::String(entry) => named.push(joined(root, entry_name(entry))),
            Value::Object(row) => {
                named.extend(row.get("path").and_then(Value::as_str).map(str::to_owned));
                let dir = row.get("dir").and_then(Value::as_str);
                let entries = row.get("files").and_then(Value::as_array);
                for entry in dir.and(entries).into_iter().flatten() {
                    let name = entry
                        .as_str()
                        .or_else(|| entry.get("name").and_then(Value::as_str));
                    named.extend(name.map(|name| joined(dir, entry_name(name))));
                }
            }
            _ => {}
        }
    }
    named.extend(
        [data, query]
            .into_iter()
            .filter_map(|value| value.get("path").and_then(Value::as_str))
            .map(str::to_owned),
    );
    named
}

/// A listing entry's name: without the fields a details view or a sort
/// adds, and without a directory's trailing `/`.
fn entry_name(entry: &str) -> &str {
    let name = octocode_runtime_base::response::groups::entry_fields(entry)
        .map_or(entry, |(name, _)| name);
    name.strip_suffix('/').unwrap_or(name)
}

/// `name` under `dir` as a local tool takes it (`.` is the listed path).
fn joined(dir: Option<&str>, name: &str) -> String {
    match dir {
        None | Some("" | ".") => name.to_owned(),
        Some(dir) => format!("{dir}/{name}"),
    }
}

/// The directory names no manifest and no warmed file sits under: the
/// default prune of every local walk (dependencies, build output, caches,
/// VCS metadata, credential stores) and the directories a server's
/// representative-file walk skips (`vendor`).
fn excluded_dir_names() -> Vec<String> {
    let mut names = octocode_runtime_base::policy::prune::defaults()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    for name in octocode_engine::lsp::config::representative_skipped_dirs() {
        if !names.iter().any(|known| known == name) {
            names.push((*name).to_owned());
        }
    }
    names
}

/// Whether `manifest` sits under an excluded directory of the tree it lies
/// in (the workspace, a checkout, an allowed root); outside every tree it
/// names nothing a call may read.
fn under_excluded_dir(paths: &PathPolicy, manifest: &Path, excluded: &[String]) -> bool {
    let Some(relative) = paths
        .tree_root(manifest)
        .and_then(|tree| manifest.strip_prefix(tree).ok().map(Path::to_path_buf))
    else {
        return true;
    };
    relative
        .parent()
        .into_iter()
        .flat_map(Path::components)
        .any(|component| {
            matches!(component, Component::Normal(name)
                if excluded.iter().any(|excluded| name == OsStr::new(excluded)))
        })
}

/// The walk bounds every manifest walk of one row shares: the workspace
/// walk's entries and wall time.
struct Budget {
    entries: usize,
    started: Instant,
}

impl Budget {
    fn new() -> Self {
        Self {
            entries: 0,
            started: Instant::now(),
        }
    }

    /// Spend one walked entry; `false` once the bounds are spent.
    fn take(&mut self) -> bool {
        self.entries += 1;
        !self.spent()
    }

    fn spent(&self) -> bool {
        self.entries > WALK_ENTRIES || self.started.elapsed() > WALK_BUDGET
    }
}

/// The first file with one of `sources`' extensions under `project`, in
/// name order, pruning `excluded` wherever it sits and honoring the call's
/// ignore rules.
fn first_source(
    paths: &PathPolicy,
    project: &Path,
    sources: &[&str],
    excluded: &[String],
    budget: &mut Budget,
) -> Option<PathBuf> {
    let walk = octocode_tools_shared::pruned_walk(
        project,
        excluded.iter().cloned(),
        paths.global_ignore(),
    )
    .sort_by_file_name(OsStr::cmp)
    .build();
    for entry in walk {
        if !budget.take() {
            return None;
        }
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let source = entry
            .path()
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|extension| sources.contains(&extension));
        if source {
            return Some(entry.into_path());
        }
    }
    None
}

/// The starts the manifests among `named` plan: one per server, at most
/// [`MAX_PREWARM_KEYS`], in the order the row names them.
pub(super) fn manifest_plans(
    paths: &PathPolicy,
    execution: &LspExecutionConfig,
    named: &[String],
) -> Vec<Planned> {
    let project_root = execution
        .invocation_dir
        .as_deref()
        .map(|dir| dir.to_string_lossy().into_owned())
        .unwrap_or_default();
    let manifests = ProjectManifests::load(&project_root, &execution.discovery());
    let excluded = excluded_dir_names();
    let mut budget = Budget::new();
    let mut walked = HashSet::new();
    let mut plans: Vec<Planned> = Vec::new();
    for name in named {
        if plans.len() >= MAX_PREWARM_KEYS || budget.spent() {
            break;
        }
        let manifest = paths.expand_and_resolve(Path::new(name));
        let sources = manifests.sources_of(&manifest);
        if sources.is_empty()
            || !manifest.exists()
            || under_excluded_dir(paths, &manifest, &excluded)
        {
            continue;
        }
        let Some(project) = manifest.parent() else {
            continue;
        };
        if !walked.insert((project.to_path_buf(), sources.join(","))) {
            continue;
        }
        let Some(file) = first_source(paths, project, &sources, &excluded, &mut budget) else {
            continue;
        };
        let Some(planned) = plan(paths, execution, &file) else {
            continue;
        };
        if plans.iter().all(|known| known.key != planned.key) {
            plans.push(planned);
        }
    }
    plans
}

#[cfg(test)]
mod tests;
