//! Name-ordered, resumable file-system queries: [`query_file_system`] walks a
//! root under ignore rules, caller filters and a policy callback.

use std::fs;
use std::path::Path;

mod compiled;
mod filters;
mod name_filter;
mod walker;

use super::walk::Stop;
use crate::error::Error;
use crate::types::fs_resume::Frame;
use crate::types::{FileSystemQueryOptions, FileSystemQueryResult};
use compiled::CompiledQuery;
use filters::{EntryKind, file_name, visit_path};
pub use filters::{has_extension, normalize_extensions};
pub use name_filter::NameFilter;
use walker::{QueryState, walk_children, walk_frame};

/// Whether the walk inspects an entry now or replays one an earlier window
/// of a resumed walk (`skip_entries`) already inspected. A policy callback
/// that counts what it leaves out counts only a [`Visit::Fresh`] entry: the
/// earlier window counted a replayed one. A fresh entry names its walk
/// position, so a window that ends at an earlier entry can drop the counts of
/// the ones after it (the window that resumes there counts them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visit {
    Fresh { position: u32 },
    Replayed,
}

impl Visit {
    /// The walk position of a fresh entry; `None` for a replayed one.
    #[must_use]
    pub fn fresh_at(self) -> Option<u32> {
        match self {
            Self::Fresh { position } => Some(position),
            Self::Replayed => None,
        }
    }
}

/// A walk's policy callback: the path, its directory-entry type (`None`
/// for the root, or when the platform did not report it) and whether the
/// entry is [`Visit::Fresh`]. `false` leaves the entry out, and a directory
/// with everything under it.
pub type EntryFilter<'a> = dyn Fn(&Path, Option<fs::FileType>, Visit) -> bool + 'a;

/// Walk `options.path` in name order, listing the entries its filters
/// match. `admit` decides each descendant before it is inspected or counted
/// (a denied directory is not entered); ignore rules and caller exclusions
/// decide it before that.
/// `stop` cancels the walk ([`ErrorKind::Cancelled`](crate::error::ErrorKind::Cancelled)).
pub fn query_file_system(
    options: FileSystemQueryOptions,
    admit: &EntryFilter<'_>,
    stop: &Stop<'_>,
) -> Result<FileSystemQueryResult, Error> {
    query_file_system_under(options, None, admit, stop)
}

/// [`query_file_system`] deciding ignored entries by `rules`, the ignore
/// rules of a walk of a directory at or above `options.path` under the same
/// global rules ([`crate::search::walk::IgnoreRules::covers`]): walks of
/// several folders under one root then read the rule files above them once.
/// Rules that do not cover the walk are not used; it builds its own.
pub fn query_file_system_under(
    options: FileSystemQueryOptions,
    rules: Option<&std::sync::Arc<crate::search::walk::IgnoreRules>>,
    admit: &EntryFilter<'_>,
    stop: &Stop<'_>,
) -> Result<FileSystemQueryResult, Error> {
    let resume = options.resume.clone();
    let query = CompiledQuery::new(options, rules)?;
    let mut state = QueryState::default();
    // A resumed walk's root was listed (and counted) by the walk it resumes.
    let root_visit = if query.skip_entries == 0 {
        Visit::Fresh { position: 0 }
    } else {
        Visit::Replayed
    };
    if !admit(&query.root, None, root_visit) {
        return Err(Error::new("Filesystem query root is denied by path policy"));
    }
    let root_metadata = fs::symlink_metadata(&query.root).map_err(|err| {
        Error::io(
            &err,
            format!(
                "Cannot access filesystem query root '{}': {err}",
                query.root.display()
            ),
        )
    })?;

    if query.include_root && query.skip_entries == 0 {
        let mut metadata = Some(root_metadata.clone());
        let kind = EntryKind::of(root_metadata.file_type());
        let name = file_name(&query.root);
        // The root's metadata is in hand, so the visit cannot fail to stat it.
        let _ = visit_path(
            &query.root,
            &name,
            0,
            kind,
            &mut metadata,
            &query,
            &mut state,
        );
    }

    if root_metadata.is_dir() && (query.recursive || !query.include_root) {
        // A cursor made by this walk's shape at the resume position continues
        // it without replaying a single entry.
        let frames = resume
            .filter(|cursor| cursor.shape == query.shape && cursor.position == query.skip_entries)
            .map(|cursor| cursor.frames);
        if let Some((first, inner)) = frames.as_deref().and_then(<[Frame]>::split_first) {
            state.position = query.skip_entries;
            walk_frame(first.clone(), inner, &query, &mut state, admit, stop)?;
        } else {
            walk_children(&query.root, 1, &query, &mut state, admit, stop)?;
        }
    } else if !root_metadata.is_dir() && !query.include_root {
        return Err(Error::new(format!(
            "Filesystem query root is not a directory: {}",
            query.root.display()
        )));
    }

    let was_capped = state.total_discovered as usize > query.limit;
    let totals = state.tally.through(u32::MAX);
    Ok(FileSystemQueryResult {
        entries: state.entries,
        total_discovered: state.total_discovered,
        was_capped,
        first_unlisted: state
            .first_unlisted
            .map(|path| path.to_string_lossy().into_owned()),
        skipped: totals.skipped,
        permission_denied: totals.permission_denied,
        denied_dirs: totals.denied_dirs,
        ignored: totals.ignored,
        hidden: totals.hidden,
        pruned_dirs: totals.pruned_dirs,
        time_cut: state.time_cut,
        walk_position: state.position,
        tally: state.tally,
        cursor: state.cursor,
        window_cursor: state.window_cursor,
        walked_dirs: state.walked_dirs,
        evaluated: state.evaluated,
    })
}

/// Replay a `Watch`-proven [`crate::search::walk::WalkSnapshot`] for a
/// `names_only`, non-resumed, recursive directory query when the entire
/// result fits within the single-window limit (`<= query.limit`), avoiding
/// all directory `readdir` syscalls. Returns `Ok(None)` when the query needs
/// live `lstat` metadata, emptiness probes, cursor resumption, or window cuts.
pub fn query_file_system_from_snapshot(
    snapshot: &crate::search::walk::WalkSnapshot,
    options: FileSystemQueryOptions,
    admit: &EntryFilter<'_>,
    stop: &Stop<'_>,
) -> Result<Option<FileSystemQueryResult>, Error> {
    use crate::search::walk::{IGNORE_FILES, SkipReason, SnapshotStep};
    use crate::types::WalkedDir;
    use std::collections::HashMap;
    use std::path::PathBuf;

    if options.resume.is_some() {
        return Ok(None);
    }
    let query = CompiledQuery::new(options, None)?;
    if query.stats_entries
        || query.empty.is_some()
        || query.skip_entries > 0
        || !query.recursive
        || query.include_root
        || query.lists.is_some()
    {
        return Ok(None);
    }
    if !admit(&query.root, None, Visit::Fresh { position: 0 }) {
        return Err(Error::new("Filesystem query root is denied by path policy"));
    }

    let mut state = QueryState::default();
    let mut skip_deeper_than: Option<u32> = None;
    let mut dir_order: Vec<PathBuf> = vec![query.root.clone()];
    type SpecialDirFacts =
        HashMap<PathBuf, (Vec<(PathBuf, bool)>, bool), foldhash::fast::FixedState>;
    let mut dir_facts: SpecialDirFacts = HashMap::default();
    dir_facts.insert(query.root.clone(), (Vec::new(), false));

    let note_special_child =
        |dir_facts: &mut SpecialDirFacts, path: &Path, file_type: Option<fs::FileType>| {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                return;
            };
            if name == ".git" {
                if let Some(parent) = path.parent()
                    && let Some(entry) = dir_facts.get_mut(parent)
                {
                    entry.1 = true;
                }
            } else if IGNORE_FILES.contains(&name)
                && let Some(parent) = path.parent()
                && let Some(entry) = dir_facts.get_mut(parent)
            {
                entry
                    .0
                    .push((path.to_path_buf(), file_type.is_some_and(|ft| ft.is_file())));
            }
        };

    for step in snapshot.steps() {
        if stop() {
            return Err(Error::cancelled());
        }
        if let Some(cut) = skip_deeper_than {
            if step.depth() > cut {
                continue;
            }
            skip_deeper_than = None;
        }
        match step {
            SnapshotStep::Error { denied, .. } => {
                state.position += 1;
                state.tally.unreadable(state.position, *denied);
            }
            SnapshotStep::LeftOut {
                reason,
                rel_path,
                shown,
                depth,
                is_dir,
                file_type,
            } => {
                let path = snapshot.resolve(rel_path);
                note_special_child(&mut dir_facts, &path, *file_type);
                if query.max_depth.is_some_and(|max| *depth > max) {
                    if *is_dir {
                        skip_deeper_than = Some(*depth);
                    }
                    continue;
                }
                if query
                    .exclude
                    .as_ref()
                    .is_some_and(|ex| crate::search::glob::matches(ex, &path, *is_dir))
                {
                    if *is_dir {
                        skip_deeper_than = Some(*depth);
                    }
                    continue;
                }
                state.position += 1;
                match reason {
                    SkipReason::Ignored => {
                        state.tally.ignored(state.position, shown.to_string());
                    }
                    SkipReason::Hidden => {
                        if admit(
                            &path,
                            *file_type,
                            Visit::Fresh {
                                position: state.position,
                            },
                        ) {
                            state.tally.hidden(state.position, shown.to_string());
                        }
                    }
                    SkipReason::Pruned => {
                        if admit(
                            &path,
                            *file_type,
                            Visit::Fresh {
                                position: state.position,
                            },
                        ) {
                            state
                                .tally
                                .pruned(state.position, shown.trim_end_matches('/').to_string());
                        }
                    }
                }
                if *is_dir {
                    skip_deeper_than = Some(*depth);
                }
            }
            SnapshotStep::Entry {
                rel_path,
                depth,
                file_type,
            } => {
                if *depth == 0 {
                    continue;
                }
                let path = snapshot.resolve(rel_path);
                note_special_child(&mut dir_facts, &path, *file_type);
                let is_dir = file_type.is_some_and(|ft| ft.is_dir());
                if query.max_depth.is_some_and(|max| *depth > max) {
                    if is_dir {
                        skip_deeper_than = Some(*depth);
                    }
                    continue;
                }
                if query
                    .exclude
                    .as_ref()
                    .is_some_and(|ex| crate::search::glob::matches(ex, &path, is_dir))
                {
                    if is_dir {
                        skip_deeper_than = Some(*depth);
                    }
                    continue;
                }
                state.position += 1;
                if !admit(
                    &path,
                    *file_type,
                    Visit::Fresh {
                        position: state.position,
                    },
                ) {
                    if is_dir {
                        skip_deeper_than = Some(*depth);
                    }
                    continue;
                }
                let dot = path
                    .file_name()
                    .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."));
                if !query.show_hidden && dot {
                    let relative = path.strip_prefix(&query.root).unwrap_or(&path);
                    let mut relative = crate::text::slash_path(relative);
                    if is_dir {
                        relative.push('/');
                    }
                    state.tally.hidden(state.position, relative);
                    if is_dir {
                        skip_deeper_than = Some(*depth);
                    }
                    continue;
                }
                let Some(ft) = *file_type else {
                    continue;
                };
                let kind = EntryKind::of(ft);
                let name = file_name(&path);
                let mut metadata = None;
                let _ = visit_path(
                    &path,
                    &name,
                    *depth,
                    kind,
                    &mut metadata,
                    &query,
                    &mut state,
                );

                // If the result overflows a single window, fall back to live
                // `query_file_system` so exact `WalkCursor` frames are built.
                if state.total_discovered as usize > query.limit
                    || query
                        .window_rows
                        .is_some_and(|w| state.total_discovered > w)
                {
                    return Ok(None);
                }

                if is_dir {
                    if query.max_depth == Some(*depth) {
                        skip_deeper_than = Some(*depth);
                    } else {
                        dir_order.push(path.clone());
                        dir_facts.entry(path).or_insert_with(|| (Vec::new(), false));
                    }
                }
            }
        }
    }

    for _ in snapshot.unreadable_ignore_files() {
        state.tally.unreadable(state.position, false);
    }

    let walked_dirs = dir_order
        .into_iter()
        .map(|path| {
            let (ignore_files, holds_git) = dir_facts.remove(&path).unwrap_or_default();
            WalkedDir {
                path,
                stamp: None,
                ignore_files,
                holds_git,
            }
        })
        .collect();

    let totals = state.tally.through(u32::MAX);
    Ok(Some(FileSystemQueryResult {
        entries: state.entries,
        total_discovered: state.total_discovered,
        was_capped: false,
        first_unlisted: None,
        skipped: totals.skipped,
        permission_denied: totals.permission_denied,
        denied_dirs: totals.denied_dirs,
        ignored: totals.ignored,
        hidden: totals.hidden,
        pruned_dirs: totals.pruned_dirs,
        time_cut: None,
        walk_position: state.position,
        tally: state.tally,
        cursor: None,
        window_cursor: None,
        walked_dirs,
        evaluated: state.evaluated,
    }))
}

#[cfg(test)]
mod tests;
