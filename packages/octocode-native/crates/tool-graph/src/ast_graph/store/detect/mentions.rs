//! The text-mention scan: one pass over the repository's text that says which
//! candidate file stems and export names it mentions, and where.
use super::mention_stream::scan_stream;
use super::mention_tokens::{BARE_CODE, Found, QUALIFIED, STEMS, WORDS};
use super::*;
use crate::ast_graph::classify::VENDORED_DIRS;
use octocode_engine::search::walk::GlobalIgnore;
use octocode_engine::stamp::{Link, Proof};
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_tools_shared::page_memo::{
    PageMemo, Proven, Watch, directory_ignore_inputs_with, repository_markers,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Largest file held whole; a larger one is read in windows ([`scan_stream`]).
pub(super) const MENTION_MAX_FILE: u64 = 2 << 20;

/// Directories the scan skips on top of the one default prune (build output,
/// deps, VCS, credential stores): vendored copies, which would mention every
/// name.
fn skipped_dirs() -> impl Iterator<Item = String> {
    VENDORED_DIRS.iter().map(|name| (*name).to_owned())
}

/// Per key, every file mentioning it with the 1-based line of its first
/// mention there, as `file:line`, files in path order.
pub(super) type Mentions = BTreeMap<String, Vec<String>>;

/// The mention scan's hits: file stems in path-like tokens, and export
/// names split by kind (`scan_mentions`).
#[derive(Default)]
pub(super) struct MentionHits {
    /// Stem keys ([`super::mention_tokens::path_key`]) in path-like tokens
    /// and whole string literals.
    pub(super) stems: Mentions,
    /// Names qualified (`index.run`, `checks/run`) in any text: a member of
    /// a loaded module, so a reference that may load the export.
    pub(super) qualified: Mentions,
    /// Bare names in source code: a reference unless the file binds that
    /// name itself.
    pub(super) bare: Mentions,
    /// Names only as bare words of non-code text (prose, a list): context,
    /// never a reference.
    pub(super) words: Mentions,
    /// Text files the scan could not read (wholly or in part), in path
    /// order: what they mention is unknown.
    pub(super) unread: Vec<String>,
    /// What proves the scan current, when it could be taken: every file and
    /// directory its walk met and the ignore inputs that shaped it.
    pub(super) proof: Option<Proof>,
}

impl MentionHits {
    /// About what the hits hold, for the memory budget.
    fn weight(&self) -> usize {
        [&self.stems, &self.qualified, &self.bare, &self.words]
            .into_iter()
            .flatten()
            .map(|(key, list)| {
                key.len()
                    + std::mem::size_of::<(String, Vec<String>)>()
                    + list
                        .iter()
                        .map(|mention| mention.len() + std::mem::size_of::<String>())
                        .sum::<usize>()
            })
            .sum::<usize>()
            + self.unread.iter().map(String::len).sum::<usize>()
    }
}

/// One text file the walk found.
struct Listed {
    path: std::path::PathBuf,
    /// Root-relative, `/`-separated: the name findings cite.
    rel: String,
    size: u64,
}

/// The text the scan may read under `root`, in path order, and the directories
/// the walk entered. Enforces `paths` (`PathPolicy`) so withheld/secret files
/// and directories are never listed or read.
fn listed_files(
    root: &std::path::Path,
    paths: &PathPolicy,
) -> (Vec<Listed>, Vec<std::path::PathBuf>) {
    let global = paths.global_ignore();
    let admission = crate::ast_graph::walk_scope::build_admission(paths, root);
    let mut withheld: Option<std::path::PathBuf> = None;
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    for entry in octocode_tools_shared::pruned_walk_in(
        root,
        true,
        skipped_dirs(),
        (octocode_engine::types::IgnorePolicy::default(), global),
        |_| true,
    )
    .build()
    .flatten()
    {
        let path = entry.path();
        if withheld.as_ref().is_some_and(|held| path.starts_with(held)) {
            continue;
        }
        if path != root && !admission.admit(path, entry.file_type(), |_| false) {
            withheld = entry
                .file_type()
                .is_some_and(|kind| kind.is_dir())
                .then(|| path.to_path_buf());
            continue;
        }
        if entry.file_type().is_some_and(|kind| kind.is_dir()) {
            dirs.push(entry.into_path());
        } else if entry.file_type().is_some_and(|kind| kind.is_file()) {
            let rel = path.strip_prefix(root).map_or_else(
                |_| path.to_string_lossy().into_owned(),
                octocode_engine::text::slash_path,
            );
            files.push(Listed {
                rel,
                size: entry.metadata().map_or(0, |meta| meta.len()),
                path: entry.into_path(),
            });
        }
    }
    files.sort_unstable_by(|a, b| a.rel.cmp(&b.rel));
    (files, dirs)
}

/// What proves a scan of `files`, walked from `root` since `started`, still
/// current: what a walk reads, stamped. `None` when one was written within the
/// settle window before it, so a later write might not move its stamp, or is an
/// ignore file no stamp can watch.
fn listing_proof(
    root: &std::path::Path,
    global: GlobalIgnore,
    files: &[Listed],
    dirs: &[std::path::PathBuf],
    started: std::time::SystemTime,
) -> Option<Proof> {
    let mut sources = files
        .iter()
        .map(|file| file.path.clone())
        .chain(dirs.iter().cloned())
        .collect::<Vec<_>>();
    let mut rules =
        octocode_engine::search::walk::external_ignore_inputs_with(root, global.clone());
    for dir in dirs {
        let inputs = directory_ignore_inputs_with(dir, root, global.clone(), |_| true);
        if inputs.untracked {
            return None;
        }
        sources.extend(inputs.files);
        rules.extend(inputs.external);
    }
    Watch {
        root,
        sources: &sources,
        rules: &rules,
        markers: &repository_markers(root),
    }
    .capture(Link::Follow, Some(started))
}

#[cfg(test)]
pub(super) fn scan_mentions(
    root: &std::path::Path,
    stems: &BTreeSet<String>,
    names: &BTreeSet<String>,
    stopped: &(dyn Fn() -> bool + Sync),
) -> Option<MentionHits> {
    if stems.is_empty() && names.is_empty() {
        return (!stopped()).then(MentionHits::default);
    }
    let paths = octocode_runtime_base::test_support::workspace_policy(root);
    scan_mentions_with_policy(root, &paths, stems, names, stopped)
}

#[cfg(test)]
pub(super) fn scan_mentions_with_policy(
    root: &std::path::Path,
    paths: &PathPolicy,
    stems: &BTreeSet<String>,
    names: &BTreeSet<String>,
    stopped: &(dyn Fn() -> bool + Sync),
) -> Option<MentionHits> {
    if stems.is_empty() && names.is_empty() {
        return (!stopped()).then(MentionHits::default);
    }
    scan_listed(&listed_files(root, paths).0, paths, stems, names, stopped)
}

/// [`scan_listed`] of `root`, kept across calls while what it read stands
/// ([`listing_proof`]): an edit, an added or removed file and a `.gitignore`
/// change all miss, with no walk on a hit. A scan with no proof runs each time.
/// `None` when `stopped` ended the scan, which keeps nothing. Short-circuits
/// with zero filesystem walks when both `stems` and `names` are empty.
pub(super) fn memoized_mentions(
    root: &std::path::Path,
    paths: &PathPolicy,
    stems: &BTreeSet<String>,
    names: &BTreeSet<String>,
    stopped: &(dyn Fn() -> bool + Sync),
) -> Option<Arc<MentionHits>> {
    if stems.is_empty() && names.is_empty() {
        return (!stopped()).then(|| Arc::new(MentionHits::default()));
    }
    static MENTIONS: PageMemo<Proven<MentionHits>> = PageMemo::reusable();
    let global = paths.global_ignore();
    let mut key = octocode_engine::digest::HashWriter::default();
    key.update(root.as_os_str().as_encoded_bytes());
    // The call's own policy and global ignore file shape the listing.
    key.update([0]);
    key.update(paths.identity().as_bytes());
    key.update([0]);
    key.update(format!("{:?}", global.file()).as_bytes());
    for set in [stems, names] {
        key.update([0]);
        for item in set {
            key.update(item);
            key.update([0]);
        }
    }
    let key = hex::encode(key.finalize());
    if let Some(kept) = MENTIONS.current(&key, "") {
        return Some(kept);
    }
    let started = octocode_engine::stamp::settle_clock();
    let (files, dirs) = listed_files(root, paths);
    let mut scanned = scan_listed(&files, paths, stems, names, stopped)?;
    scanned.proof = listing_proof(root, global, &files, &dirs, started);
    let scanned = Arc::new(scanned);
    if let Some(proof) = &scanned.proof {
        let bytes = scanned.weight() + proof.weight();
        MENTIONS.put_proven(
            key,
            String::new(),
            bytes,
            proof.clone(),
            Arc::clone(&scanned),
        );
    }
    Some(scanned)
}

/// One pass over the repository's text: which candidate file stems appear as
/// path-like tokens (`'./worker.ts'`, `"src/tool.ts"`) or whole string
/// literals (`'worker'`, a name a loader builds a path from) and which export names
/// appear as identifiers, and where: every file, with its first line. This is
/// the SCARF/vulture "is it mentioned anywhere" safety check. A name in a
/// source file (any grammar the engine parses, or script-bearing markup:
/// [`octocode_syntax::signatures::languages::may_reference_code`])
/// or qualified by a module path or object (`mod.run`, `index.run`) is a
/// reference; a bare word of other text (a README's "run") is only a word.
/// Workers hold one file's text at a time, or one window of a larger file.
/// `None` when `stopped` ended the scan.
fn scan_listed(
    files: &[Listed],
    paths: &PathPolicy,
    stems: &BTreeSet<String>,
    names: &BTreeSet<String>,
    stopped: &(dyn Fn() -> bool + Sync),
) -> Option<MentionHits> {
    if stopped() {
        return None;
    }
    if files.is_empty() || (stems.is_empty() && names.is_empty()) {
        return Some(MentionHits::default());
    }
    let keys = Keys::new(stems, names);
    let next = AtomicUsize::new(0);
    let aborted = std::sync::atomic::AtomicBool::new(false);
    let _computing = octocode_engine::cpu::host().enter();
    let workers = octocode_engine::cpu::host().share().min(files.len());
    struct AbortOnUnwind<'a> {
        aborted: &'a std::sync::atomic::AtomicBool,
        completed: bool,
    }
    impl Drop for AbortOnUnwind<'_> {
        fn drop(&mut self) {
            if !self.completed {
                self.aborted
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
    let batches = match octocode_engine::cpu::run_parallel(workers, |_| {
        let mut guard = AbortOnUnwind {
            aborted: &aborted,
            completed: false,
        };
        let mut hits = Vec::new();
        while !aborted.load(Ordering::Relaxed)
            && let Some(file) = files
                .get(next.fetch_add(1, Ordering::Relaxed))
                .filter(|_| !stopped())
        {
            let (local, unread) = scan_file(file, paths, &keys, stopped);
            if unread || local.iter().any(|kind| !kind.is_empty()) {
                hits.push((file.rel.as_str(), local, unread));
            }
        }
        guard.completed = true;
        hits
    }) {
        Ok(batches) => batches,
        Err(panic) => panic.resume_unwind(),
    };
    let found = batches.into_iter().flatten().collect::<Vec<_>>();
    (!stopped()).then(|| assemble(found))
}

/// The hits of one file, and whether it could not be read (wholly or in
/// part). Withheld files are refused by `paths` before opening and never
/// cited in mentions or `unread`. Binary content is no text: none, and read.
fn scan_file<'k>(
    file: &Listed,
    paths: &PathPolicy,
    keys: &Keys<'k>,
    stopped: &(dyn Fn() -> bool + Sync),
) -> (Found<'k>, bool) {
    let Ok(valid) = paths.validate_read(&file.path) else {
        return (Found::default(), false);
    };
    let read_path = &valid.canonical;
    let extension = octocode_engine::text::extension_of(&file.rel, true, "");
    let code = octocode_syntax::signatures::languages::may_reference_code(&extension);
    let limit = if file.size <= MENTION_MAX_FILE {
        MENTION_MAX_FILE
    } else {
        match large_file(read_path) {
            Some(Large::Windows(source)) => return scan_stream(source, code, keys, stopped),
            Some(Large::Whole) => file.size,
            None => return (Found::default(), true),
        }
    };
    let Ok(source) = octocode_engine::text::read_regular(read_path, limit) else {
        return (Found::default(), true);
    };
    // The one source admission: binary refused, any text decoded as the
    // reader tools show it.
    let Ok(decoded) = source.admit(octocode_engine::text::Decoding::Lenient) else {
        return (Found::default(), false);
    };
    (scan_text(&decoded.text, code, keys), false)
}

/// How a file past [`MENTION_MAX_FILE`] is read.
enum Large {
    Windows(std::fs::File),
    /// BOM-marked UTF-16 decodes only as a whole.
    Whole,
}

fn large_file(path: &std::path::Path) -> Option<Large> {
    use std::io::{Read, Seek};
    let (mut source, _) = octocode_engine::text::open_regular(path).ok()?;
    let mut mark = [0; 2];
    let marked = source.read_exact(&mut mark).is_ok();
    source.rewind().ok()?;
    Some(if marked && octocode_engine::text::has_utf16_bom(&mark) {
        Large::Whole
    } else {
        Large::Windows(source)
    })
}

/// Per key, its mentions: files in path order, so each key lists its files in
/// path order whatever order the workers read them in.
fn assemble(mut files: Vec<(&str, Found<'_>, bool)>) -> MentionHits {
    files.sort_unstable_by(|a, b| a.0.cmp(b.0));
    let mut hits: [Mentions; 4] = Default::default();
    let mut unread = Vec::new();
    for (rel, local, failed) in &files {
        if *failed {
            unread.push((*rel).to_owned());
        }
        for (mentions, mine) in hits.iter_mut().zip(local) {
            for (key, line) in mine {
                match mentions.get_mut(*key) {
                    Some(list) => list.push(format!("{rel}:{line}")),
                    None => {
                        mentions.insert((*key).to_owned(), vec![format!("{rel}:{line}")]);
                    }
                }
            }
        }
    }
    let mut take = |kind: usize| std::mem::take(&mut hits[kind]);
    MentionHits {
        stems: take(STEMS),
        qualified: take(QUALIFIED),
        bare: take(BARE_CODE),
        words: take(WORDS),
        unread,
        proof: None,
    }
}

/// The `file:line` mentions of `key` in files other than `subject`.
pub(super) fn mentions_outside(hits: &Mentions, key: &str, subject: &str) -> Vec<String> {
    hits.get(key)
        .into_iter()
        .flatten()
        .filter(|mention| {
            mention
                .rsplit_once(':')
                .is_none_or(|(file, _)| file != subject)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests;
