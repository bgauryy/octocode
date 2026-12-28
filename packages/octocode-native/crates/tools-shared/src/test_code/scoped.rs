//! A scope over one request: which files a walk reads and which sites it keeps,
//! counting what it leaves out, and the same scope for the engine's text search.
use super::{Keep, TestCodeIndex, lock};
use octocode_contract_types::TestCode;
use octocode_engine::types::TestCodeExcluded;
use octocode_runtime_base::policy::path::PathPolicy;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A scope over one request's walk: which files it reads and which sites
/// it keeps, counting what it leaves out.
pub struct Scoped {
    keep: Keep,
    index: TestCodeIndex,
    files: std::sync::atomic::AtomicU32,
    lines: std::sync::atomic::AtomicU32,
    /// Read files a site showed to be wholly on the side left out.
    whole: Mutex<HashSet<PathBuf>>,
}

impl Scoped {
    /// The scope a `testCode` field asks for; `None` keeps everything.
    pub fn of(scope: Option<TestCode>, paths: &PathPolicy) -> Option<Self> {
        Keep::of(scope).map(|keep| Self {
            keep,
            index: TestCodeIndex::new(paths),
            files: std::sync::atomic::AtomicU32::new(0),
            lines: std::sync::atomic::AtomicU32::new(0),
            whole: Mutex::new(HashSet::new()),
        })
    }

    /// Whether the walk reads the entry `path`: a directory always; a file
    /// unless where it lies puts it on the other side (counted, left
    /// unread). One a `#[path]` mounts is read, then left out by its sites.
    pub fn reads(&self, path: &Path, is_dir: bool) -> bool {
        if is_dir {
            return true;
        }
        let test = self.index.test_path_unread(path);
        let read = match self.keep {
            Keep::Production => !test,
            Keep::Test => test || TestCodeIndex::may_hold_test_code(path),
        };
        if !read {
            self.files
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        read
    }

    /// Whether the site at 1-based `line` of the file `path` stays. One
    /// left out is counted: by its file when the file lies wholly on the
    /// side left out (as the text search counts it), else as a line.
    pub fn keeps(&self, path: &Path, line: u32) -> bool {
        let kept = self.sides(path, line);
        if !kept {
            let test_kept = self.keep == Keep::Test;
            if octocode_engine::types::wholly_left_out(test_kept, &self.index.spans(path)) {
                lock(&self.whole).insert(path.to_path_buf());
            } else {
                self.lines
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        kept
    }

    /// A snippet has no path or parent module. Its only test sites are
    /// Rust items gated in the supplied text. Use the same scan as a file,
    /// giving the fallback parser a Rust extension without reading a path.
    /// Count excluded sites as lines, since no file was scanned.
    pub fn inline_filter(&self, parser: Option<&str>, source: &str) -> impl Fn(u32) -> bool {
        let facts = (parser == Some("rust") && source.contains("cfg"))
            .then(|| TestCodeIndex::facts(Path::new("content.rs"), source));
        move |line| {
            let test = facts
                .as_ref()
                .is_some_and(|facts| super::in_spans(&facts.test_lines, line));
            let kept = self.keep.keeps(test);
            if !kept {
                self.lines
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            kept
        }
    }

    /// [`Self::keeps`] uncounted: for a pass that repeats one that counted.
    pub fn sides(&self, path: &Path, line: u32) -> bool {
        self.keep.keeps(self.index.is_test_line(path, line))
    }

    /// Whether a listing lists the entry `path`: a directory by its path,
    /// a file when it is (or is not) test code whole. A file only partly
    /// test code is production code here. Uncounted: a listing counts what
    /// it leaves out by walk position.
    pub fn lists(&self, path: &Path, is_dir: bool) -> bool {
        self.keep.keeps(if is_dir {
            self.index.test_dir(path)
        } else {
            self.index.test_file(path)
        })
    }

    /// What proves the verdicts so far ([`TestCodeIndex::proof`]).
    pub fn proof(&self, started: std::time::SystemTime) -> Option<octocode_engine::stamp::Proof> {
        self.index.proof(started)
    }

    /// Every path the verdicts so far read or found absent.
    pub fn watched(&self) -> Vec<PathBuf> {
        self.index.watched()
    }

    /// The Rust files a verdict needed and could not read
    /// ([`TestCodeIndex::unread`]).
    pub fn unread(&self) -> Vec<PathBuf> {
        self.index.unread()
    }

    /// Of [`Self::excluded`]'s files, those the walk left unread by where they
    /// lie ([`Self::reads`]): what the walk decided, not what reading a file
    /// showed.
    pub fn left_unread(&self) -> u32 {
        self.files.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// What the scope left out so far.
    pub fn excluded(&self) -> TestCodeExcluded {
        let whole = octocode_engine::num::saturating_u32(lock(&self.whole).len());
        TestCodeExcluded {
            files: self
                .files
                .load(std::sync::atomic::Ordering::Relaxed)
                .saturating_add(whole),
            lines: self.lines.load(std::sync::atomic::Ordering::Relaxed),
        }
    }
}

/// The engine text search's scope for `keep`, reading spans through `index`.
pub fn text_scope(keep: Keep, index: Arc<TestCodeIndex>) -> octocode_engine::types::TestCodeScope {
    let (by_path, unread) = (Arc::clone(&index), Arc::clone(&index));
    octocode_engine::types::TestCodeScope {
        keep_test: keep == Keep::Test,
        test_path: Arc::new(move |path| by_path.test_path(path)),
        unread_test_path: Arc::new(move |path| unread.test_path_unread(path)),
        may_hold: Arc::new(TestCodeIndex::may_hold_test_code),
        spans: Arc::new(move |path| index.spans(path)),
    }
}
