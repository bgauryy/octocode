//! What a built graph depends on besides the sources it parsed, and how to
//! tell it has not changed: a persisted snapshot (graphBuild reuse,
//! graphQuery `stale`) records digests of the linking configs it read.
//!
//! Linking reads manifests and compiler configs (`tsconfig.json`,
//! `package.json`, `Cargo.toml`, `go.mod`, ...) beside the scanned files and
//! up the root's ancestors inside its repository, so those directories are
//! the scope of every freshness check.
use octocode_runtime_base::policy::path::PathPolicy;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Config files hashed in full up to this size; a larger one is
/// fingerprinted by size and modification time.
const MAX_DIGESTED_CONFIG_BYTES: usize = 16 << 20;

/// Files whose change invalidates everything below their directory: the
/// manifests, workspace lists and compiler configs a linking step reads
/// (module resolution, workspace discovery, `cargo metadata --no-deps`).
/// A file no step reads, such as a lockfile, changes nothing in the graph.
pub(crate) fn is_global_config(path: &str) -> bool {
    use super::store::workspace::{MANIFEST_FILES, REQUIREMENTS_FILES};
    let name = path.rsplit('/').next().unwrap_or(path);
    MANIFEST_FILES.contains(&name)
        || REQUIREMENTS_FILES.contains(&name)
        || matches!(
            name,
            "pnpm-workspace.yaml" | "go.work" | "compile_commands.json" | "jsconfig.json"
        )
        || (name.starts_with("tsconfig") && name.ends_with(".json"))
}

/// The directories a build of `root` read: `root`, every directory holding
/// one of `files` (root-relative, `/`-separated) up to `root`, and the
/// root's ancestors inside its repository (outer manifests are read up to
/// the repository root).
pub(super) fn scope_dirs<'a>(
    root: &Path,
    files: impl IntoIterator<Item = &'a str>,
) -> BTreeSet<PathBuf> {
    let mut dirs = BTreeSet::from([root.to_path_buf()]);
    for file in files {
        let mut rest = file;
        while let Some((dir, _)) = rest.rsplit_once('/') {
            if !dirs.insert(root.join(dir)) {
                break;
            }
            rest = dir;
        }
    }
    if let Some(repository) = octocode_engine::search::repository::nearest(root) {
        dirs.extend(
            root.ancestors()
                .skip(1)
                .take_while(|dir| dir.starts_with(repository))
                .map(Path::to_path_buf),
        );
    }
    dirs
}

/// The linking configs in `dirs` the path policy lets a build read, keyed by
/// their path relative to `root` (`../package.json` for an ancestor's), each
/// with a content fingerprint.
pub(crate) fn config_inputs(
    paths: &PathPolicy,
    root: &Path,
    dirs: &BTreeSet<PathBuf>,
) -> BTreeMap<String, String> {
    let mut inputs = BTreeMap::new();
    for dir in dirs {
        let Some(prefix) = relative_dir(root, dir) else {
            continue;
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !is_global_config(&name) || !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            let path = entry.path();
            let Ok(valid) = paths.validate_read(&path) else {
                continue;
            };
            if let Some(fingerprint) = fingerprint(&valid.canonical) {
                inputs.insert(format!("{prefix}{name}"), fingerprint);
            }
        }
    }
    inputs
}

/// The configs of `inputs` (keyed as [`config_inputs`] keys them) that lie
/// in one of `dirs`: what a read of those directories alone would record.
pub(crate) fn inputs_in(
    inputs: &BTreeMap<String, String>,
    root: &Path,
    dirs: &BTreeSet<PathBuf>,
) -> BTreeMap<String, String> {
    let prefixes = dirs
        .iter()
        .filter_map(|dir| relative_dir(root, dir))
        .collect::<BTreeSet<_>>();
    inputs
        .iter()
        .filter(|(key, _)| {
            let prefix = key.rsplit_once('/').map_or("", |(dir, _)| dir);
            let prefix = if prefix.is_empty() {
                String::new()
            } else {
                format!("{prefix}/")
            };
            prefixes.contains(&prefix)
        })
        .map(|(key, digest)| (key.clone(), digest.clone()))
        .collect()
}

/// `dir` relative to `root` as a key prefix (`""`, `src/`, `../`); `None`
/// for a directory that is neither below nor above `root`.
fn relative_dir(root: &Path, dir: &Path) -> Option<String> {
    if let Ok(below) = dir.strip_prefix(root) {
        let below = octocode_engine::text::slash_path(below);
        return Some(if below.is_empty() {
            below
        } else {
            format!("{below}/")
        });
    }
    let above = root.strip_prefix(dir).ok()?.components().count();
    Some("../".repeat(above))
}

fn fingerprint(path: &Path) -> Option<String> {
    match octocode_tools_shared::source::read_bounded(path, MAX_DIGESTED_CONFIG_BYTES) {
        Ok(bytes) => Some(octocode_engine::digest::sha256(&bytes)),
        Err(_) => {
            let meta = std::fs::metadata(path).ok()?;
            if let Some(stamp) = octocode_engine::stamp::SourceStamp::of(&meta) {
                return Some(format!(
                    "size:{}:mtime:{}:ctime:{}:ino:{}",
                    stamp.size, stamp.modified_ns, stamp.changed_ns, stamp.inode
                ));
            }
            let modified = meta
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_nanos();
            Some(format!("size:{}:mtime:{modified}", meta.len()))
        }
    }
}

/// How the recorded config inputs differ from the current ones:
/// `(key, "changed" | "missing" | "added")`, sorted by key.
pub(crate) fn config_changes(
    recorded: &BTreeMap<String, String>,
    current: &BTreeMap<String, String>,
) -> Vec<(String, &'static str)> {
    let mut changes = Vec::new();
    for (key, digest) in recorded {
        match current.get(key) {
            None => changes.push((key.clone(), "missing")),
            Some(now) if now != digest => changes.push((key.clone(), "changed")),
            Some(_) => {}
        }
    }
    for key in current.keys() {
        if !recorded.contains_key(key) {
            changes.push((key.clone(), "added"));
        }
    }
    changes.sort();
    changes
}

#[cfg(test)]
mod tests;
