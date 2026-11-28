//! What a saved answer may depend on: the workspace fingerprint, and which
//! files and directories may be saved at all (never dependencies, build
//! output or generated files).

use super::*;

/// How far the workspace fingerprint walks: past either bound the workspace
/// has no fingerprint, and its symbol answers are neither read nor saved, so
/// the request runs live, exactly as without the store. The bound caps what
/// an optional speed-up costs a first page (the walk runs beside the live
/// request; a save awaits its end); it never cuts or changes an answer.
#[derive(Clone, Copy, Debug)]
pub(in crate::lsp_search) struct Bound {
    /// Files the fingerprint covers.
    pub(in crate::lsp_search) files: usize,
    /// The walk's time.
    pub(in crate::lsp_search) time: Duration,
}

/// The fingerprint walk's bound.
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "a cost cap on an optional speed-up, not a wait: past it the call runs live, unchanged"
    )
)]
pub(in crate::lsp_search) const WALK_BOUND: Bound = Bound {
    files: 20_000,
    time: Duration::from_millis(500),
};

/// What the workspace fingerprint covers.
pub(in crate::lsp_search) struct Fingerprint {
    pub(in crate::lsp_search) digest: String,
    /// The files of the server's extensions it covers: a workspace answer
    /// naming any other file is not saved.
    pub(in crate::lsp_search) covered: HashSet<PathBuf>,
}

/// The digest over (relative path, size, modification time) of every file
/// under `root` with an extension of `include` (every file when it is empty)
/// and of every project file, walked as the scope walk walks: ignore rules,
/// hidden entries, and the default prune of dependency, build-output and
/// VCS directories; generated and minified files are left out. `None` past
/// `bound`, when `stopped` says so, when an entry cannot be read, and when a
/// covered file was written within [`scope::FRESH_MTIME`] of the walk: a
/// same-tick edit could keep its stamp.
pub(in crate::lsp_search) fn workspace_fingerprint(
    root: &Path,
    include: &[String],
    global: GlobalIgnore,
    bound: Bound,
    stopped: &dyn Fn() -> bool,
) -> Option<Fingerprint> {
    let began = Instant::now();
    let now = SystemTime::now();
    let extensions = include
        .iter()
        .filter_map(|glob| glob.strip_prefix("*."))
        .collect::<Vec<_>>();
    let mut lines = Vec::new();
    let mut covered = HashSet::new();
    let walk = octocode_tools_shared::pruned_walk_under(
        root,
        true,
        [],
        (octocode_engine::types::IgnorePolicy::default(), global),
    )
    .build();
    for entry in walk {
        if stopped() || began.elapsed() > bound.time {
            return None;
        }
        let entry = entry.ok()?;
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let path = entry.path();
        let name = path.file_name()?.to_string_lossy();
        if octocode_runtime_base::policy::discovery::generated_file_pattern(&name).is_some() {
            continue;
        }
        let family = extensions.is_empty()
            || path.extension().is_some_and(|extension| {
                extensions.contains(&extension.to_string_lossy().as_ref())
            });
        if !family && !scope::PROJECT_FILES.contains(&name.as_ref()) {
            continue;
        }
        if lines.len() >= bound.files {
            return None;
        }
        let meta = entry.metadata().ok()?;
        let written = meta.modified().ok()?;
        if !now
            .duration_since(written)
            .is_ok_and(|age| age >= scope::FRESH_MTIME)
        {
            return None;
        }
        let stamp = octocode_engine::stamp::SourceStamp::of(&meta)?;
        let relative = path.strip_prefix(root).unwrap_or(path);
        lines.push(format!(
            "{}\u{0}{}\u{0}{}",
            relative.to_string_lossy(),
            stamp.size,
            stamp.modified_ns
        ));
        if family {
            covered.insert(path.to_path_buf());
        }
    }
    lines.sort_unstable();
    Some(Fingerprint {
        digest: octocode_engine::digest::sha256(lines.join("\n").as_bytes()),
        covered,
    })
}

/// Whether an answer about `file` may be saved: it is under one of `roots`,
/// no directory between such a root and it is one the scope walk's default
/// prune drops (dependencies, build output, VCS metadata), and its name is
/// not a generated or minified file's.
pub(in crate::lsp_search) fn savable_file(
    file: &Path,
    roots: &[&Path],
    global: GlobalIgnore,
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
pub(super) fn savable_dir(dir: &Path, roots: &[&Path], global: GlobalIgnore) -> bool {
    let mut held = false;
    for root in roots {
        let Ok(relative) = dir.strip_prefix(root) else {
            continue;
        };
        held = true;
        let walk =
            octocode_runtime_base::policy::prune::OwnWalk::with_defaults(root, true, [], global);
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
pub(super) fn names_only(answer: &Value, covered: &HashSet<PathBuf>) -> bool {
    render::items(answer).iter().all(|symbol| {
        symbol
            .pointer("/location/uri")
            .and_then(Value::as_str)
            .is_some_and(|uri| covered.contains(Path::new(&render::uri_to_path(uri))))
    })
}
