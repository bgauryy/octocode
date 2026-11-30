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
    files: 100_000,
    time: Duration::from_millis(500),
};

/// What the workspace fingerprint covers.
#[derive(Clone)]
pub(in crate::lsp_search) struct Fingerprint {
    pub(in crate::lsp_search) digest: String,
    /// The files of the server's extensions it covers: a workspace answer
    /// naming any other file is not saved.
    pub(in crate::lsp_search) covered: Arc<HashSet<PathBuf>>,
}

struct SettledWorkspaceFingerprint {
    file_count: usize,
    fingerprint: Fingerprint,
}

static WORKSPACE_FINGERPRINTS: octocode_tools_shared::page_memo::PageMemo<
    octocode_tools_shared::page_memo::Proven<SettledWorkspaceFingerprint>,
> = octocode_tools_shared::page_memo::PageMemo::new();

const ANY_POLICY: &str = "";

#[derive(Default)]
struct WalkRead {
    watched: Vec<PathBuf>,
    stamped: Vec<(PathBuf, octocode_engine::stamp::SourceStamp)>,
    rules: Vec<PathBuf>,
    untracked: bool,
}

impl WalkRead {
    fn enter(&mut self, dir: &Path, walk_root: &Path, global: GlobalIgnore) {
        let inputs = octocode_tools_shared::page_memo::directory_ignore_inputs_with(
            dir,
            walk_root,
            global,
            |_| true,
        );
        self.watched.push(dir.to_path_buf());
        self.watched.extend(inputs.files);
        self.rules.extend(inputs.external);
        self.untracked |= inputs.untracked;
    }

    fn absorb(&mut self, other: Self) {
        self.watched.extend(other.watched);
        self.stamped.extend(other.stamped);
        self.rules.extend(other.rules);
        self.untracked |= other.untracked;
    }

    fn proof(self, root: &Path, started: SystemTime) -> Option<octocode_engine::stamp::Proof> {
        if self.untracked {
            return None;
        }
        octocode_tools_shared::page_memo::Watch {
            root,
            sources: &self.watched,
            rules: &self.rules,
            markers: &octocode_tools_shared::page_memo::repository_markers(root),
        }
        .capture_with_taken(
            octocode_engine::stamp::Link::Itself,
            Some(started),
            self.stamped,
        )
    }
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
    stopped: &(dyn Fn() -> bool + Sync),
) -> Option<Fingerprint> {
    if stopped() {
        return None;
    }
    let key = format!("{}\u{1}{}", root.to_string_lossy(), include.join("\u{0}"));
    if let Some(kept) = WORKSPACE_FINGERPRINTS.current(&key, ANY_POLICY) {
        return (kept.file_count <= bound.files).then(|| kept.fingerprint.clone());
    }

    let began = Instant::now();
    let now = SystemTime::now();
    let started = octocode_engine::stamp::settle_clock();
    let extensions = include
        .iter()
        .filter_map(|glob| glob.strip_prefix("*."))
        .collect::<Vec<_>>();
    let lines = std::sync::Mutex::new(Vec::new());
    let covered = std::sync::Mutex::new(HashSet::new());
    let read = std::sync::Mutex::new(WalkRead::default());
    let counted = std::sync::atomic::AtomicUsize::new(0);
    let abandoned = std::sync::atomic::AtomicBool::new(false);

    struct Worker<'a> {
        lines: Vec<String>,
        covered: Vec<PathBuf>,
        read: WalkRead,
        merged: (
            &'a std::sync::Mutex<Vec<String>>,
            &'a std::sync::Mutex<HashSet<PathBuf>>,
            &'a std::sync::Mutex<WalkRead>,
        ),
        abandoned: &'a std::sync::atomic::AtomicBool,
    }
    impl Drop for Worker<'_> {
        fn drop(&mut self) {
            if self.abandoned.load(Ordering::Relaxed) {
                return;
            }
            self.merged
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .append(&mut self.lines);
            self.merged
                .1
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend(self.covered.drain(..));
            self.merged
                .2
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .absorb(std::mem::take(&mut self.read));
        }
    }

    octocode_tools_shared::pruned_walk_under(
        root,
        true,
        [],
        (octocode_engine::types::IgnorePolicy::default(), global),
    )
    .build_parallel()
    .run(|| {
        let mut worker = Worker {
            lines: Vec::new(),
            covered: Vec::new(),
            read: WalkRead::default(),
            merged: (&lines, &covered, &read),
            abandoned: &abandoned,
        };
        let extensions = &extensions;
        let counted = &counted;
        let abandoned = &abandoned;
        Box::new(move |entry| {
            if abandoned.load(Ordering::Relaxed) {
                return ignore::WalkState::Quit;
            }
            if stopped() || began.elapsed() > bound.time {
                abandoned.store(true, Ordering::Relaxed);
                return ignore::WalkState::Quit;
            }
            let Ok(entry) = entry else {
                abandoned.store(true, Ordering::Relaxed);
                return ignore::WalkState::Quit;
            };
            let Some(ft) = entry.file_type() else {
                return ignore::WalkState::Continue;
            };
            let path = entry.path();
            if ft.is_dir() {
                worker.read.enter(path, root, global);
                return ignore::WalkState::Continue;
            }
            if !ft.is_file() {
                return ignore::WalkState::Continue;
            }
            let Some(name) = path.file_name().map(|n| n.to_string_lossy()) else {
                return ignore::WalkState::Continue;
            };
            if octocode_runtime_base::policy::discovery::generated_file_pattern(&name).is_some() {
                return ignore::WalkState::Continue;
            }
            let family = extensions.is_empty()
                || path.extension().is_some_and(|extension| {
                    extensions.contains(&extension.to_string_lossy().as_ref())
                });
            if !family && !scope::PROJECT_FILES.contains(&name.as_ref()) {
                return ignore::WalkState::Continue;
            }
            let prev = counted.fetch_add(1, Ordering::Relaxed);
            if prev >= bound.files {
                abandoned.store(true, Ordering::Relaxed);
                return ignore::WalkState::Quit;
            }
            let Ok(meta) = entry.metadata() else {
                abandoned.store(true, Ordering::Relaxed);
                return ignore::WalkState::Quit;
            };
            let Ok(written) = meta.modified() else {
                abandoned.store(true, Ordering::Relaxed);
                return ignore::WalkState::Quit;
            };
            if !now
                .duration_since(written)
                .is_ok_and(|age| age >= scope::FRESH_MTIME)
            {
                abandoned.store(true, Ordering::Relaxed);
                return ignore::WalkState::Quit;
            }
            let Some(stamp) = octocode_engine::stamp::SourceStamp::of(&meta) else {
                abandoned.store(true, Ordering::Relaxed);
                return ignore::WalkState::Quit;
            };
            let relative = path.strip_prefix(root).unwrap_or(path);
            worker.lines.push(format!(
                "{}\u{0}{}\u{0}{}",
                relative.to_string_lossy(),
                stamp.size,
                stamp.modified_ns
            ));
            let owned = path.to_path_buf();
            if family {
                worker.covered.push(owned.clone());
            }
            worker.read.stamped.push((owned, stamp));
            ignore::WalkState::Continue
        })
    });

    if abandoned.load(Ordering::Relaxed) {
        return None;
    }
    let mut lines = lines.into_inner().ok()?;
    let covered = Arc::new(covered.into_inner().ok()?);
    let mut read = read.into_inner().ok()?;
    read.rules
        .extend(octocode_engine::search::walk::external_ignore_inputs_with(
            root, global,
        ));
    lines.sort_unstable();
    let file_count = lines.len();
    if file_count > bound.files {
        return None;
    }
    let mut hasher = octocode_engine::digest::HashWriter::default();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            hasher.update(b"\n");
        }
        hasher.update(line.as_bytes());
    }
    let found = Fingerprint {
        digest: hex::encode(hasher.finalize()),
        covered,
    };
    if let Some(proof) = read.proof(root, started) {
        let covered_bytes: usize = found.covered.iter().map(|p| 32 + p.as_os_str().len()).sum();
        let weight = 128 + found.digest.len() + covered_bytes + proof.weight();
        WORKSPACE_FINGERPRINTS.put_proven(
            key,
            ANY_POLICY.to_owned(),
            weight,
            proof,
            Arc::new(SettledWorkspaceFingerprint {
                file_count,
                fingerprint: found.clone(),
            }),
        );
    }
    Some(found)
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
