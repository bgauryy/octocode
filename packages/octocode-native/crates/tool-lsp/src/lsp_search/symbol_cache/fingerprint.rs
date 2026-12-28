//! What a saved answer may depend on: the workspace fingerprint, and which
//! files and directories may be saved at all (never dependencies, build
//! output or generated files).

use super::*;

/// What the workspace fingerprint covers.
#[derive(Clone)]
pub(in crate::lsp_search) struct Fingerprint {
    pub(in crate::lsp_search) digest: String,
    /// The files of the server's extensions it covers: a workspace answer
    /// naming any other file is not saved.
    pub(in crate::lsp_search) covered:
        Arc<std::collections::HashSet<PathBuf, foldhash::fast::FixedState>>,
}

/// Digest over every non-generated family and project file under `root`,
/// folded directly into [`scope::FingerprintScope`]'s single `Watch`-proven
/// `PageMemo` entry so settled trees share one memoized projection and freshly
/// edited files are content-hashed without a secondary `DERIVED` memo. `None`
/// only when `stopped` ends the walk or an entry cannot be stamped consistently.
pub(in crate::lsp_search) fn workspace_fingerprint(
    root: &Path,
    include: &[String],
    global: GlobalIgnore,
    stopped: &(dyn Fn() -> bool + Sync),
) -> Option<Fingerprint> {
    if stopped() {
        return None;
    }
    let observed = octocode_engine::stamp::settle_clock();
    let (digest, covered) = (scope::FingerprintScope {
        root,
        server_root: None,
        include,
        cargo_caches_unloaded: false,
        global_ignore: global,
    })
    .workspace_fingerprint(observed, stopped)?;
    Some(Fingerprint { digest, covered })
}

/// Whether an answer about `file` may be saved: it is under one of `roots`,
/// no directory between such a root and it is one the scope walk's default
/// prune drops (dependencies, build output, VCS metadata), and its name is
/// not a generated or minified file's.
pub(in crate::lsp_search) fn savable_file(
    file: &Path,
    roots: &[&Path],
    global: &GlobalIgnore,
) -> bool {
    file.file_name().is_some_and(|name| {
        octocode_runtime_base::policy::discovery::generated_file_pattern(&name.to_string_lossy())
            .is_none()
    }) && file
        .parent()
        .is_some_and(|parent| savable_dir(parent, roots, global))
}

/// Whether `dir` is, or lies below, one of `roots` without passing through a
/// directory the default prune drops below that root.
pub(super) fn savable_dir(dir: &Path, roots: &[&Path], global: &GlobalIgnore) -> bool {
    let mut held = false;
    for (index, root) in roots.iter().enumerate() {
        let Ok(relative) = dir.strip_prefix(root) else {
            continue;
        };
        held = true;
        // The scope and server often share a root. Only directories
        // below each distinct root require its pruning rules.
        if relative.as_os_str().is_empty() || roots[..index].contains(root) {
            continue;
        }
        let walk = octocode_runtime_base::policy::prune::OwnWalk::with_defaults(
            root,
            true,
            [],
            global.clone(),
        );
        let mut below = root.to_path_buf();
        for component in relative.components() {
            below.push(component);
            if walk.prunes(&below, true) {
                return false;
            }
        }
    }
    held
}

/// Whether every symbol of a `workspace/symbol` `answer` lies in a file of
/// `covered`.
pub(super) fn names_only(
    answer: &Value,
    covered: &std::collections::HashSet<PathBuf, foldhash::fast::FixedState>,
) -> bool {
    render::items(answer).iter().all(|symbol| {
        symbol
            .pointer("/location/uri")
            .or_else(|| symbol.get("uri"))
            .and_then(Value::as_str)
            .is_some_and(|uri| covered.contains(Path::new(&render::uri_to_path(uri))))
    })
}

#[cfg(test)]
mod tests;
