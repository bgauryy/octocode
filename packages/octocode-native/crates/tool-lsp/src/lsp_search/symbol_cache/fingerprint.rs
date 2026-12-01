//! What a saved answer may depend on: the workspace fingerprint, and which
//! files and directories may be saved at all (never dependencies, build
//! output or generated files).

use super::*;
use std::collections::BTreeMap;

/// What the workspace fingerprint covers.
#[derive(Clone)]
pub(in crate::lsp_search) struct Fingerprint {
    pub(in crate::lsp_search) digest: String,
    /// The files of the server's extensions it covers: a workspace answer
    /// naming any other file is not saved.
    pub(in crate::lsp_search) covered: Arc<HashSet<PathBuf>>,
}

struct DerivedWorkspaceFingerprint {
    source_entries: Arc<BTreeMap<String, String>>,
    fingerprint: Fingerprint,
}

static DERIVED: octocode_tools_shared::page_memo::PageMemo<DerivedWorkspaceFingerprint> =
    octocode_tools_shared::page_memo::PageMemo::new();

const ANY_POLICY: &str = "";

/// Digest over every non-generated family and project file under `root`,
/// reusing [`scope::scope_fingerprint`] so settled trees share one
/// `Watch`-proven snapshot and freshly edited files are content-hashed
/// instead of disabling the symbol cache. `None` only when `stopped` ends
/// the walk or an entry cannot be stamped consistently.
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
    let (_scope_digest, entries) = scope::scope_fingerprint(
        &scope::FingerprintScope {
            root,
            server_root: None,
            include,
            cargo_caches_unloaded: false,
            global_ignore: global,
        },
        observed,
        stopped,
    )?;

    let key = format!("{}\u{1}{}", root.to_string_lossy(), include.join("\u{0}"));
    if let Some(hit) = DERIVED
        .get(&key, ANY_POLICY, |kept| {
            Arc::ptr_eq(&kept.source_entries, &entries).then(|| kept.fingerprint.clone())
        })
        .flatten()
    {
        return Some(hit);
    }

    let extensions = include
        .iter()
        .filter_map(|glob| glob.strip_prefix("*."))
        .collect::<Vec<_>>();
    let mut covered = HashSet::new();
    let mut hasher = octocode_engine::digest::HashWriter::default();
    let mut first_line = true;

    for (relative, stamp) in entries.iter() {
        let rel_path = Path::new(relative.as_str());
        let Some(name) = rel_path.file_name().map(|n| n.to_string_lossy()) else {
            continue;
        };
        if octocode_runtime_base::policy::discovery::generated_file_pattern(&name).is_some() {
            continue;
        }
        let family = extensions.is_empty()
            || rel_path.extension().is_some_and(|extension| {
                extensions.contains(&extension.to_string_lossy().as_ref())
            });
        if !family && !scope::PROJECT_FILES.contains(&name.as_ref()) {
            continue;
        }
        if !first_line {
            hasher.update(b"\n");
        }
        first_line = false;
        hasher.update(relative.as_bytes());
        hasher.update(b"\0");
        hasher.update(stamp.as_bytes());
        if family {
            covered.insert(root.join(rel_path));
        }
    }

    let covered = Arc::new(covered);
    let found = Fingerprint {
        digest: hex::encode(hasher.finalize()),
        covered,
    };
    let covered_bytes: usize = found
        .covered
        .iter()
        .map(|path| 32 + path.as_os_str().len())
        .sum();
    let weight = 128 + found.digest.len() + covered_bytes;
    DERIVED.put(
        key,
        ANY_POLICY.to_owned(),
        weight,
        DerivedWorkspaceFingerprint {
            source_entries: entries,
            fingerprint: found.clone(),
        },
    );
    Some(found)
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
    for root in roots {
        let Ok(relative) = dir.strip_prefix(root) else {
            continue;
        };
        held = true;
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
pub(super) fn names_only(answer: &Value, covered: &HashSet<PathBuf>) -> bool {
    render::items(answer).iter().all(|symbol| {
        symbol
            .pointer("/location/uri")
            .and_then(Value::as_str)
            .is_some_and(|uri| covered.contains(Path::new(&render::uri_to_path(uri))))
    })
}
