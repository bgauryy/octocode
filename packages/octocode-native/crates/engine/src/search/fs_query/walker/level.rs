//! Iterative directory driver: steps through the top [`ActiveLevel`] entry by
//! entry, pushing child directories onto the heap stack and popping exhausted
//! levels with zero call-stack recursion.

use std::fs;
use std::path::Path;

use super::super::compiled::{CompiledQuery, Verdict};
use super::super::filters::{EntryKind, lstat, visit_path, visit_replayed};
use super::super::{EntryFilter, Visit};
use super::{ActiveLevel, FrameEnter, QueryState, enter_frame};
use crate::error::Error;
use crate::search::walk::read_ahead;
use crate::search::walk::{DirRules, Stop};
use crate::types::fs_resume::{Child, Frame};

/// Queue the directories of `children` (entries of `base`) the walk would
/// enter, as far as their names and ignore rules tell, to be read ahead: a dot
/// or ignored one can be far larger than the rest of the tree.
fn queue_ahead(
    children: &[Child],
    base: &Path,
    query: &CompiledQuery,
    state: &mut QueryState,
    rules: Option<&DirRules>,
) {
    let Some(ahead) = state.ahead.as_mut() else {
        return;
    };
    ahead.queue(
        children
            .iter()
            .filter(|child| child.file_type.is_some_and(|kind| kind.is_dir()))
            .filter(|child| query.show_hidden || !child.name.as_encoded_bytes().starts_with(b"."))
            .map(|child| base.join(&child.name))
            .filter(|dir| {
                query
                    .ignore_rules
                    .as_ref()
                    .zip(rules)
                    .is_none_or(|(ignore, rules)| !ignore.is_ignored_in(rules, dir, true))
            })
            .map(read_ahead::Key::from),
    );
}

/// Whether the walk's time budget ran out at this entry, which it then names,
/// leaving the cursor that resumes there. The budget starts at the first new
/// entry, which a positive budget always inspects: every resumed window makes
/// progress.
fn time_ran_out(
    base: &std::path::Path,
    file_name: &std::ffi::OsStr,
    query: &CompiledQuery,
    state: &mut QueryState,
) -> bool {
    let Some(budget) = query.time_budget else {
        return false;
    };
    let first = state.deadline.is_none();
    let deadline = *state
        .deadline
        .get_or_insert_with(|| query.walk_clock.now() + budget);
    if (first && !budget.is_zero()) || query.walk_clock.now() < deadline {
        return false;
    }
    let path = base.join(file_name);
    let relative = path.strip_prefix(&query.root).unwrap_or(&path);
    state.time_cut = Some(crate::text::slash_path(relative));
    state.cursor = Some(state.cursor(query.shape, None));
    true
}

pub(super) fn drive_levels(
    levels: &mut Vec<ActiveLevel>,
    query: &CompiledQuery,
    state: &mut QueryState,
    admit: &EntryFilter<'_>,
    stop: &Stop<'_>,
) -> Result<(), Error> {
    while let Some(level) = levels.len().checked_sub(1) {
        let index = state.stack[level].next;
        if index >= levels[level].children.len() {
            state.stack.pop();
            if let Some(finished_level) = levels.pop()
                && let Some(dir) = finished_level.passed
                && let Some(ahead) = state.ahead.as_mut()
            {
                ahead.drop_unused(&dir);
            }
            continue;
        }

        if let Some(dir) = levels[level].passed.take()
            && let Some(ahead) = state.ahead.as_mut()
        {
            ahead.drop_unused(&dir);
        }
        if levels[level].reads_next && !levels[level].queued && state.ahead.is_some() {
            levels[level].queued = true;
            let base = state.stack[level].base.clone();
            queue_ahead(
                &levels[level].children[index..],
                &base,
                query,
                state,
                levels[level].rules.as_ref(),
            );
        }

        // The next entry of this directory a resume inspects.
        state.stack[level].next = index;
        // Look ahead to one additional matching entry before declaring overflow.
        // Reaching the stored-entry cap alone does not prove the scan is partial.
        if query.stop_at_limit && state.total_discovered as usize > query.limit {
            return Ok(());
        }
        if stop() {
            return Err(Error::cancelled());
        }

        let base = state.stack[level].base.clone();
        let depth = state.stack[level].depth;
        let file_type = levels[level].children[index].file_type;
        let child_name = levels[level].children[index].name.clone();
        let file_name = child_name.as_os_str();

        // The leading `skip_entries` entries were inspected by the walk this
        // one resumes: replayed below. They and the `budget_after` ones spend
        // none of the time budget.
        let replaying = state.position < query.skip_entries;
        if state.position >= query.budget_from && time_ran_out(&base, file_name, query, state) {
            return Ok(());
        }
        state.position += 1;
        state.stack[level].next = index + 1;

        let path = base.join(file_name);
        let mut metadata = None;
        let kind = match file_type {
            Some(file_type) => EntryKind::of(file_type),
            // A replayed entry was counted by the walk it resumes.
            None if replaying => match fs::symlink_metadata(&path) {
                Ok(meta) => meta.file_type().into(),
                Err(_) => continue,
            },
            None => match lstat(&path, state) {
                Some(meta) => metadata.insert(meta).file_type().into(),
                None => continue,
            },
        };
        let is_directory = kind.is_dir;
        if is_directory {
            levels[level].passed = Some(path.clone());
        }
        // A replayed entry only counts, unless the caller reads what the replay
        // lists: the walk it resumes listed it or not, and entered it or not
        // by this same verdict, which only a directory's entry needs again.
        if replaying && query.replayed.is_none() && !(query.recursive && is_directory) {
            continue;
        }
        let visit = if replaying {
            Visit::Replayed
        } else {
            Visit::Fresh {
                position: state.position,
            }
        };
        match query.verdict(
            &path,
            file_name,
            is_directory,
            (file_type, visit),
            admit,
            levels[level].rules.as_ref(),
        ) {
            Verdict::Ignored { counted } => {
                if counted && !replaying {
                    let relative = path.strip_prefix(&query.root).unwrap_or(&path);
                    let mut relative = crate::text::slash_path(relative);
                    if is_directory {
                        relative.push('/');
                    }
                    state.tally.ignored(state.position, relative);
                }
                continue;
            }
            Verdict::Hidden => {
                if !replaying {
                    let relative = path.strip_prefix(&query.root).unwrap_or(&path);
                    let mut relative = crate::text::slash_path(relative);
                    if is_directory {
                        relative.push('/');
                    }
                    state.tally.hidden(state.position, relative);
                }
                continue;
            }
            Verdict::Pruned => {
                if !replaying {
                    let relative = path.strip_prefix(&query.root).unwrap_or(&path);
                    state
                        .tally
                        .pruned(state.position, crate::text::slash_path(relative));
                }
                continue;
            }
            Verdict::Left => continue,
            Verdict::Enters => {}
        }

        let lossy_name = file_name.to_string_lossy();
        if replaying {
            visit_replayed(
                &path,
                &lossy_name,
                (depth, kind),
                &mut metadata,
                query,
                state,
            );
        } else {
            let listed = state.entries.len();
            if visit_path(&path, &lossy_name, depth, kind, &mut metadata, query, state).is_err() {
                continue;
            }
            if state.entries.len() > listed && state.position > 0 {
                state.listed += 1;
                if query.window_rows == Some(state.listed) {
                    let entering = (query.recursive && is_directory).then(|| Frame {
                        base: path.clone(),
                        depth: depth.saturating_add(1),
                        children: None,
                        read_at: None,
                        next: 0,
                    });
                    state.window_cursor = Some(state.cursor(query.shape, entering));
                }
            }
        }

        if query.recursive && is_directory {
            let child_frame = Frame {
                base: path,
                depth: depth.saturating_add(1),
                children: None,
                read_at: None,
                next: 0,
            };
            match enter_frame(child_frame, query, state, levels) {
                FrameEnter::Pushed => {
                    if state.finished(query) {
                        return Ok(());
                    }
                }
                FrameEnter::Skipped => {
                    if state.finished(query) {
                        return Ok(());
                    }
                }
                FrameEnter::Late => return Ok(()),
            }
        }
    }
    Ok(())
}
