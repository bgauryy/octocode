//! Compiled ignore files, kept across walks while the file keeps its stamp.
//!
//! Every walk of a directory reads its `.gitignore`/`.ignore`, a
//! repository's `info/exclude` and the global excludes file, and compiles
//! each into a glob set: the same files, compiled again by every walk of the
//! same tree (structureSearch's folder counts walk each folder at its depth
//! limit, and localSearch, structureSearch and a default prune each build their own
//! rules). A file is compiled once per settled stamp: a later walk stats it,
//! and reads and compiles it again only when the stamp moved.

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use octocode_io::memo::Memo;

use crate::stamp::SourceStamp;

/// A compiled rule file and the stamp its file had when it was read.
struct Compiled {
    stamp: SourceStamp,
    rules: Arc<Gitignore>,
}

/// Rule files compiled under a settled stamp, keyed by the directory their
/// patterns are relative to and the file. A cache-bypass scope reads and
/// compiles every file again.
static COMPILED: Memo<(PathBuf, PathBuf), Compiled> = Memo::new(&crate::memory::MEMORY).reusable();

#[cfg(test)]
thread_local! {
    /// Rule files this thread read and compiled.
    pub(crate) static RULE_FILES_COMPILED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What a rule file holds for a walk.
pub(crate) enum RuleFile {
    /// No regular file is there: no rules.
    Absent,
    /// Its rules, compiled.
    Read(Arc<Gitignore>),
    /// It exists but could not be read: the rules of what was read (none
    /// when nothing was), and why the read failed.
    Unreadable(Arc<Gitignore>, std::io::ErrorKind),
}

/// The empty rule set every absent rule file shares.
pub(crate) fn empty() -> Arc<Gitignore> {
    static EMPTY: LazyLock<Arc<Gitignore>> = LazyLock::new(|| Arc::new(Gitignore::empty()));
    Arc::clone(&EMPTY)
}

/// The rules of `file` with patterns relative to `root`, as a walk applies
/// them: a malformed line is skipped and the others apply. Read and compiled
/// only when no compilation under the file's current settled stamp is kept.
pub(crate) fn rule_file(root: &Path, file: &Path) -> RuleFile {
    let Ok(meta) = std::fs::metadata(file) else {
        return RuleFile::Absent;
    };
    if !meta.is_file() {
        return RuleFile::Absent;
    }
    // Stamped before the read: a write after it moves the stamp, so a kept
    // compilation is never newer than the stamp it is kept under.
    let stamp = SourceStamp::settled(&meta, crate::stamp::settle_clock());
    let key = (root.to_path_buf(), file.to_path_buf());
    if let Some(stamp) = stamp
        && let Some(kept) = COMPILED.get_try_with(&key, |kept, _, _| {
            (kept.stamp == stamp).then(|| Arc::clone(&kept.rules))
        })
    {
        return RuleFile::Read(kept);
    }
    #[cfg(test)]
    RULE_FILES_COMPILED.with(|compiled| compiled.set(compiled.get() + 1));
    let mut builder = GitignoreBuilder::new(root);
    let unreadable = builder
        .add(file)
        .and_then(|error| error.io_error().map(std::io::Error::kind));
    let rules = Arc::new(builder.build().unwrap_or_else(|_| Gitignore::empty()));
    if let Some(kind) = unreadable {
        return RuleFile::Unreadable(rules, kind);
    }
    if let Some(stamp) = stamp {
        COMPILED.insert(
            key,
            Compiled {
                stamp,
                rules: Arc::clone(&rules),
            },
            weight(&meta, root, file),
            None,
        );
    }
    RuleFile::Read(rules)
}

/// The heap a kept compilation holds, estimated from what it is built of: the
/// two paths of its key, its patterns' text (the file's bytes, kept as
/// written and as globs) and the matcher compiled from them, which grows with
/// that text.
fn weight(meta: &std::fs::Metadata, root: &Path, file: &Path) -> usize {
    const MATCHER_BYTES_PER_PATTERN_BYTE: usize = 8;
    let text = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    root.as_os_str()
        .len()
        .saturating_add(file.as_os_str().len())
        .saturating_add(std::mem::size_of::<Compiled>())
        .saturating_add(text.saturating_mul(MATCHER_BYTES_PER_PATTERN_BYTE))
}
