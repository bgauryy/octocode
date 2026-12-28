//! The walk itself: directories read in name order (some read ahead), each
//! entry decided, listed, counted, and the walk's position kept for a resume.
//!
//! Driven iteratively over an explicit heap stack (`Vec<ActiveLevel>` paired
//! 1-to-1 with [`QueryState::stack`]) with zero call-stack recursion and no
//! arbitrary depth ceiling.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use super::EntryFilter;
use super::compiled::CompiledQuery;
use crate::error::Error;
use crate::search::walk::read_ahead::{self, ReadAhead};
use crate::search::walk::{DirRules, Stop, listed, listed_rules};
use crate::types::fs_resume::{Child, Frame, WalkCursor, WalkTally};
use crate::types::{EvaluatedEntry, FileSystemEntry, WalkedDir};

mod level;

use level::drive_levels;

/// Minimum child directories at the root directory that trigger immediate
/// background [`ReadAhead`] at depth 1 instead of waiting for sequential reads.
const EAGER_ROOT_READ_AHEAD_DIRS: usize = 4;

#[derive(Default)]
pub(super) struct QueryState {
    /// When the walk stops at its next entry; set when the first new entry
    /// is reached, so replayed entries spend none of the budget.
    pub(super) deadline: Option<Instant>,
    /// Entries inspected so far, replayed ones included.
    pub(super) position: u32,
    pub(super) entries: Vec<FileSystemEntry>,
    /// Entries listed (stored, the root excepted) so far.
    pub(super) listed: u32,
    pub(super) total_discovered: u32,
    /// The first match the entry limit left unlisted.
    pub(super) first_unlisted: Option<PathBuf>,
    pub(super) tally: WalkTally,
    pub(super) time_cut: Option<String>,
    /// The directories the walk is inside, outermost first.
    pub(super) stack: Vec<Frame>,
    /// Where the walk stood when it was cut by time.
    pub(super) cursor: Option<WalkCursor>,
    /// Where the walk stood at the `window_rows`-th listed entry.
    pub(super) window_cursor: Option<WalkCursor>,
    /// Directories the walk entered, as their listings showed them.
    pub(super) walked_dirs: Vec<WalkedDir>,
    /// What decided the listing without showing on one of its rows
    /// ([`crate::types::FileSystemQueryResult::evaluated`]).
    pub(super) evaluated: Vec<EvaluatedEntry>,
    /// Directories the walk read, itself or ahead.
    pub(super) directories_read: u32,
    /// The workers reading the walk's next directories.
    pub(super) ahead: Option<ReadAhead>,
    /// The directory the walk is about to enter, read early for what its
    /// listing shows ([`entered_empty`]).
    read_first: Option<(PathBuf, Children)>,
}

/// Heap-allocated iteration state paired 1-to-1 with [`QueryState::stack`].
pub(super) struct ActiveLevel {
    pub(super) children: Arc<Vec<Child>>,
    pub(super) rules: Option<DirRules>,
    pub(super) reads_next: bool,
    pub(super) passed: Option<PathBuf>,
    pub(super) queued: bool,
}

pub(super) enum FrameEnter {
    Pushed,
    Skipped,
    Late,
}

impl QueryState {
    /// Count an entry or directory that could not be read.
    pub(super) fn unreadable(&mut self, err: &std::io::Error) {
        let denied = err.kind() == std::io::ErrorKind::PermissionDenied;
        self.tally.unreadable(self.position, denied);
    }

    /// Count a directory whose listing failed, naming it.
    pub(super) fn unreadable_dir(&mut self, err: &std::io::Error, dir: &Path) {
        let denied = err.kind() == std::io::ErrorKind::PermissionDenied;
        self.tally
            .unreadable_dir(self.position, denied, dir.to_string_lossy().into_owned());
    }

    /// Where the walk stands: the directories it is inside and, when the
    /// walk is about to enter one, that directory.
    pub(super) fn cursor(&self, shape: u64, entering: Option<Frame>) -> WalkCursor {
        let mut frames = self.stack.clone();
        frames.extend(entering);
        WalkCursor {
            position: self.position,
            shape,
            frames,
        }
    }

    /// The walk has nothing more to inspect: out of time or past the limit.
    pub(super) fn finished(&self, query: &CompiledQuery) -> bool {
        self.time_cut.is_some()
            || (query.stop_at_limit && self.total_discovered as usize > query.limit)
    }
}

/// Walk the directory `base` (a fresh one: read now) and everything under it.
pub(super) fn walk_children(
    base: &Path,
    depth: u32,
    query: &CompiledQuery,
    state: &mut QueryState,
    admit: &EntryFilter<'_>,
    stop: &Stop<'_>,
) -> Result<(), Error> {
    let frame = Frame {
        base: base.to_path_buf(),
        depth,
        children: None,
        read_at: None,
        next: 0,
    };
    walk_frame(frame, &[], query, state, admit, stop)
}

/// What reading a directory the walk enters gave.
enum Children {
    Read {
        children: Vec<Child>,
        read_at: Option<std::time::SystemTime>,
        stamp: Option<crate::stamp::SourceStamp>,
        /// Every entry of the listing could be read.
        complete: bool,
    },
    /// Past `max_depth` or unreadable (counted, unless the walk this one
    /// resumes counted it): nothing to walk.
    None,
    /// The walk's time budget ran out while the listing was read: the walk
    /// stops before the directory's first entry, and the window that
    /// resumes it lists the directory whole.
    Late,
}

/// A directory's entries in walk order ([`Children`]).
fn read_children(
    base: &Path,
    depth: u32,
    query: &CompiledQuery,
    state: &mut QueryState,
) -> Children {
    if let Some((dir, children)) = state.read_first.take()
        && dir == base
    {
        return children;
    }
    // The walk this one resumes read this directory when it inspected the
    // entry that led here (the root: before its first entry), and counted
    // what failed to read: counted again, a failure would show twice.
    let reread = query.skip_entries > 0 && state.position <= query.skip_entries;
    if query.max_depth.is_some_and(|max_depth| depth > max_depth) {
        return Children::None;
    }

    // The deadline is set once the window inspected a new entry, so a
    // directory the window starts in (the root, a resumed one) is always
    // listed and every window makes progress.
    let deadline = state.deadline.map(|at| (at, &query.walk_clock));
    let taken = match state.ahead.as_mut() {
        Some(ahead) => ahead.take(base, deadline),
        None => read_ahead::Taken::NotQueued,
    };
    let listing = match taken {
        read_ahead::Taken::Read(listing) => listing,
        read_ahead::Taken::Late | read_ahead::Taken::Stopped => return Children::Late,
        read_ahead::Taken::NotQueued => {
            match read_ahead::read_listing_until(base, deadline, read_ahead::Detail::Stamped) {
                Some(listing) => listing,
                None => return Children::Late,
            }
        }
    };
    state.directories_read += 1;
    // Read errors are surfaced as skips.
    let (children, errors) = match listing.entries {
        Ok(read) => read,
        Err(err) => {
            if state.ahead.is_none()
                && state.directories_read == read_ahead::START_AFTER_DIRECTORIES
            {
                state.ahead =
                    ReadAhead::start(crate::cpu::host().share(), read_ahead::Detail::Stamped);
            }
            if !reread {
                state.unreadable_dir(&err, base);
            }
            return Children::None;
        }
    };
    if state.ahead.is_none() {
        let eager_root = query.recursive
            && depth == 1
            && query.max_depth.is_none_or(|max| max > 1)
            && children
                .iter()
                .filter(|child| child.file_type.is_some_and(|kind| kind.is_dir()))
                .take(EAGER_ROOT_READ_AHEAD_DIRS)
                .count()
                >= EAGER_ROOT_READ_AHEAD_DIRS;
        if eager_root || state.directories_read >= read_ahead::START_AFTER_DIRECTORIES {
            state.ahead = ReadAhead::start(crate::cpu::host().share(), read_ahead::Detail::Stamped);
        }
    }
    if !reread {
        for err in &errors {
            state.unreadable(err);
        }
    }
    Children::Read {
        complete: errors.is_empty(),
        children,
        read_at: listing.read_at,
        stamp: listing.stamp,
    }
}

/// Whether the directory `base`, an entry at `depth`, holds no entries, from
/// the listing the walk is about to enter it by, which it keeps for that.
/// `None` when no listing tells: the walk will not enter it, or the walk's
/// time ran out during the read. One it cannot read counts as not empty.
pub(super) fn entered_empty(
    base: &Path,
    depth: u32,
    query: &CompiledQuery,
    state: &mut QueryState,
) -> Option<bool> {
    let entered = depth.saturating_add(1);
    if !query.recursive || query.max_depth.is_some_and(|max_depth| entered > max_depth) {
        return None;
    }
    let children = read_children(base, entered, query, state);
    let empty = match &children {
        Children::Read {
            children, complete, ..
        } => Some(*complete && children.is_empty()),
        Children::None => Some(false),
        Children::Late => None,
    };
    state.read_first = Some((base.to_path_buf(), children));
    empty
}

/// The directory `base` as its listing shows it, for the caller of the walk.
fn walked_dir(
    base: &Path,
    stamp: Option<crate::stamp::SourceStamp>,
    children: &[Child],
) -> WalkedDir {
    WalkedDir {
        path: base.to_path_buf(),
        stamp,
        ignore_files: crate::search::walk::IGNORE_FILES
            .iter()
            .filter_map(|name| {
                let regular = listed(children, name)?
                    .file_type
                    .is_some_and(|kind| kind.is_file());
                Some((base.join(name), regular))
            })
            .collect(),
        holds_git: listed(children, ".git").is_some(),
    }
}

/// Prepare and push a single directory frame onto `state.stack` and `levels`.
pub(super) fn enter_frame(
    mut frame: Frame,
    query: &CompiledQuery,
    state: &mut QueryState,
    levels: &mut Vec<ActiveLevel>,
) -> FrameEnter {
    let (children, complete) = match frame.children.clone() {
        Some(children) => {
            state
                .walked_dirs
                .push(walked_dir(&frame.base, None, &children));
            (children, true)
        }
        None => match read_children(&frame.base, frame.depth, query, state) {
            Children::Read {
                children,
                read_at,
                stamp,
                complete,
            } => {
                frame.read_at = read_at;
                state
                    .walked_dirs
                    .push(walked_dir(&frame.base, stamp, &children));
                (Arc::new(children), complete)
            }
            Children::None => return FrameEnter::Skipped,
            Children::Late => {
                let relative = frame.base.strip_prefix(&query.root).unwrap_or(&frame.base);
                let mut cut = crate::text::slash_path(relative);
                cut.push('/');
                state.time_cut = Some(cut);
                state.cursor = Some(state.cursor(query.shape, Some(frame)));
                return FrameEnter::Late;
            }
        },
    };
    // A listing that read every entry shows whether the directory holds a
    // rule file; one that did not leaves the rules to their own stats.
    let rules = query
        .ignore_rules
        .as_ref()
        .map(|rules| rules.enter(&frame.base, complete.then(|| listed_rules(&children))));
    // An ignore file that cannot be read applied no rules: counted as an
    // unreadable entry, once (a resumed walk replays this directory).
    if let Some(rules) = &rules
        && !(query.skip_entries > 0 && state.position <= query.skip_entries)
    {
        for file in rules.unreadable() {
            state.unreadable(&std::io::Error::from(file.kind));
        }
    }
    let reads_next = query.recursive
        && query
            .max_depth
            .is_none_or(|max_depth| frame.depth < max_depth);
    frame.children = Some(children.clone());
    state.stack.push(frame);
    levels.push(ActiveLevel {
        children,
        rules,
        reads_next,
        passed: None,
        queued: false,
    });
    FrameEnter::Pushed
}

/// Walk `frame` from its `next` entry on, entering `inner` (a cursor's deeper
/// directories, outermost first) before continuing each parent level.
pub(super) fn walk_frame(
    frame: Frame,
    inner: &[Frame],
    query: &CompiledQuery,
    state: &mut QueryState,
    admit: &EntryFilter<'_>,
    stop: &Stop<'_>,
) -> Result<(), Error> {
    let mut levels = Vec::with_capacity(inner.len() + 8);
    for next_frame in std::iter::once(frame).chain(inner.iter().cloned()) {
        match enter_frame(next_frame, query, state, &mut levels) {
            FrameEnter::Pushed => {}
            FrameEnter::Skipped => break,
            FrameEnter::Late => {
                state.stack.clear();
                return Ok(());
            }
        }
    }
    let result = drive_levels(&mut levels, query, state, admit, stop);
    state.stack.clear();
    result
}
