//! The files a scope's text scan reads, delegating kept directory walks to
//! [`octocode_tools_shared::workspace_walk`] (`SNAPSHOTS`) without maintaining
//! a duplicate file-list memo.
use super::spelling_index::WordSearch;
use super::*;
use octocode_engine::search::text_search::TextSearchPathFilter;
use octocode_runtime_base::policy::path::DiscoveryWalk;

/// The files the shared kept [`WalkSnapshot`](octocode_engine::types::WalkSnapshot)
/// of `root` lists for `include`, while its `Watch` proof holds.
pub(super) fn current(
    root: &str,
    include: &[String],
    policy: &PathPolicy,
) -> Option<Arc<[PathBuf]>> {
    octocode_tools_shared::workspace_walk::current_files(Path::new(root), include, policy)
}

/// The walk's path filter: the discovery walk's verdicts and the default
/// directory prune of every local walk, recording the admitted files of this
/// scan so [`super::spelling_index`] can warm from them while the shared
/// [`octocode_tools_shared::workspace_walk`] memo holds the `Watch`-proven tree.
pub(super) struct Recorder {
    walk: DiscoveryWalk<'static>,
    /// The rooted default prune, with the directories `include` names
    /// lifted ([`octocode_runtime_base::policy::prune::rooted_under`]): the callback's form of
    /// the one prune every local walk applies.
    prune: Option<octocode_engine::search::walk::RootedPrune>,
    root: PathBuf,
    /// A bounded reach: the walk lists every file, the search reads only
    /// these ([`super::reach::Searched`]).
    searched: Option<Arc<super::reach::Searched>>,
    files: Mutex<Vec<PathBuf>>,
}

impl Recorder {
    pub(super) fn new(
        policy: &PathPolicy,
        root: &str,
        include: &[String],
        searched: Option<Arc<super::reach::Searched>>,
    ) -> Self {
        let root = PathBuf::from(root);
        Self {
            walk: DiscoveryWalk::owned(policy.clone()),
            prune: octocode_runtime_base::policy::prune::rooted_under(
                &root,
                true,
                include,
                policy.global_ignore(),
            ),
            root,
            searched,
            files: Mutex::default(),
        }
    }

    fn files(&self) -> std::sync::MutexGuard<'_, Vec<PathBuf>> {
        self.files
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The files this finished walk listed. Cross-request reuse lives in the
    /// shared [`octocode_tools_shared::workspace_walk`] snapshot memo.
    pub(super) fn keep(&self, _include: &[String], _started: SystemTime) -> Arc<[PathBuf]> {
        std::mem::take(&mut *self.files()).into()
    }

    /// Whether the default prune leaves out `path`: a directory below the
    /// root (the root itself is walked).
    fn prunes(&self, path: &Path, is_dir: bool) -> bool {
        is_dir
            && path != self.root
            && self
                .prune
                .as_ref()
                .is_some_and(|prune| prune.prunes(path, true))
    }
}

impl TextSearchPathFilter for Recorder {
    fn allows(&self, path: &Path, is_dir: bool) -> bool {
        !self.prunes(path, is_dir) && self.walk.allows(path, is_dir)
    }

    fn allows_entry(&self, path: &Path, file_type: Option<std::fs::FileType>) -> bool {
        let allowed = !self.prunes(path, file_type.is_some_and(|kind| kind.is_dir()))
            && self.walk.allows_entry(path, file_type);
        if allowed && file_type.is_some_and(|kind| kind.is_file()) {
            self.files().push(path.to_path_buf());
            // Listed whatever the reach; read only within it.
            return self
                .searched
                .as_ref()
                .is_none_or(|searched| searched.holds(path));
        }
        allowed
    }
}

/// The listed `files` that spell `symbol` as a word, as they are now, as a
/// walk's search would find them: a file too large to scan or unreadable is
/// not listed by either. `None` when `stopped` ended the search. `clock` is the
/// request's settle clock.
pub(super) fn spelling(
    files: &[PathBuf],
    symbol: &str,
    clock: SystemTime,
    stopped: &(dyn Fn() -> bool + Sync),
) -> Option<BTreeSet<String>> {
    let search = WordSearch::new(
        symbol,
        Some(octocode_engine::search::text_search::DEFAULT_MAX_LINE_SEARCH_FILE_BYTES),
        clock,
    );
    let (found, read_all) = crate::lsp_search::words::files_spelling(files, stopped, |file| {
        search.file_spells(file).unwrap_or(false)
    });
    read_all.then(|| {
        found
            .into_iter()
            .map(|file| file.to_string_lossy().into_owned())
            .collect()
    })
}

#[cfg(test)]
mod tests;
