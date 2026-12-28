//! The entry count a folder at the listing's depth limit states (`name/ (n)`,
//! the form ghStructure gives a folder): how many entries a listing one level
//! deeper shows in it, by the listing's own walk rules (dot entries, ignore
//! rules, default excludes, the path policy) and not its name filters, so an
//! empty folder and a full one read apart without another call. Counted for
//! the rows a page may list, one shallow walk each, in a listing grouped by
//! directory (a rank lists each entry with its one ranked value instead).
//!
//! A page's counts are kept across calls under one proof ([`proof`]): each
//! counted folder, every directory between it and the listed root, the rule
//! files of each and those outside the walk, and the repository markers above
//! the root. A repeat of the page over unchanged folders walks none of them.
use super::listing::Listing;
use super::probe::FilterProbe;
use super::rows::{EntryKind, Row};
use super::walk_policy::{WalkLeft, WalkPolicy};
use octocode_engine::stamp::{Link, Proof};
use octocode_engine::types::FileSystemQueryOptions;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::response::result::ToolError;
use octocode_tools_shared::page_memo::{
    PageMemo, Proven, Watch, directory_ignore_inputs_with, repository_markers,
};
use std::path::Path;
use std::sync::Arc;

/// Each page's counts, in the order of its counted folders, keyed by the
/// page's snapshot, the global rules and the folders ([`kept_key`]) under
/// the path policy, while their [`proof`] holds.
static KEPT: PageMemo<Proven<[Option<usize>]>> = PageMemo::reusable();

/// Each of `rows` that is a folder at `q`'s depth limit, its page entry in
/// `entries` (the same order) with the count of what it holds as its first
/// field. A folder whose walk fails states no count: what it holds is unknown,
/// never none. `snapshot` binds the query and the walk's rows: with the
/// folders it keys the counts kept for a repeat.
pub(super) fn counted<Q: Listing>(
    q: &Q,
    (root, rows, snapshot): (&Path, &[Row], &str),
    entries: &mut [(String, String)],
    paths: &PathPolicy,
    cancel: &dyn CancellationCheck,
) -> Result<(), ToolError> {
    // A size, line, date or name rank lists flat, each entry's one value its
    // rank: a count there would read as that value.
    let Some(limit) = q
        .depth_limit()
        .filter(|_| !super::rows::lists_flat(&q.sort()))
    else {
        return Ok(());
    };
    let targets = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.kind == EntryKind::Directory && row.path.split('/').count() == limit)
        .map(|(at, _)| at)
        .collect::<Vec<_>>();
    cancel.check().map_err(ToolError::cancelled)?;
    if targets.is_empty() {
        return Ok(());
    }
    let folders = targets
        .iter()
        .map(|&at| rows[at].source.as_path())
        .collect::<Vec<_>>();
    let global = paths.global_ignore();
    let key = kept_key(snapshot, &global, &folders);
    let policy = paths.identity();
    let counts = match KEPT.current(&key, &policy) {
        Some(kept) => kept,
        None => {
            // Taken before the walks read what it proves.
            let proof = proof(root, paths, &folders);
            let counts = walked_counts(q, (root, &folders), paths, cancel)?;
            if let Some(proof) = proof
                && counts.iter().all(Option::is_some)
            {
                let bytes = key.len()
                    + policy.len()
                    + proof.weight()
                    + size_of_val(counts.as_ref())
                    + size_of::<Proven<[Option<usize>]>>();
                KEPT.put_proven(key, policy, bytes, proof, Arc::clone(&counts));
            }
            counts
        }
    };
    for (&at, count) in targets.iter().zip(counts.iter()) {
        if let (Some(count), Some((_, text))) = (count, entries.get_mut(at)) {
            *text = with_count(text, *count);
        }
    }
    Ok(())
}

/// The count of each of `folders` (in order), one shallow walk each under
/// the ignore rules of the listing's `root`.
fn walked_counts<Q: Listing>(
    q: &Q,
    (root, folders): (&Path, &[&Path]),
    paths: &PathPolicy,
    cancel: &dyn CancellationCheck,
) -> Result<Arc<[Option<usize>]>, ToolError> {
    #[cfg(test)]
    COUNT_WALKS.with(|walks| walks.set(walks.get() + folders.len()));
    // One set of ignore rules for the listing's root serves every count: the
    // rule files above the listing and in the folders between it and each
    // counted one are read once per call, not once per folder.
    let rules = (!q.engine_options(root).ignore.include_ignored).then(|| {
        Arc::new(octocode_engine::search::walk::IgnoreRules::with_global(
            root,
            paths.global_ignore(),
        ))
    });
    // Each count opens and lists a directory: the measured opener ceiling
    // of line counts holds for these walks too.
    let workers = octocode_tools_shared::workers::workers(
        folders.len(),
        Some(super::rows::FILE_OPEN_WORKERS),
    );
    let mut counts = octocode_engine::cpu::run_parallel(workers, |worker| {
        (worker..folders.len())
            .step_by(workers)
            .map(|nth| (nth, held(q, folders[nth], (paths, rules.as_ref()), cancel)))
            .collect::<Vec<_>>()
    })
    .map_err(|_| {
        ToolError::new(
            octocode_contract_types::ErrorCode::ExecutionFailed,
            "a worker counting the folders failed",
        )
    })?
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    cancel.check().map_err(ToolError::cancelled)?;
    counts.sort_by_key(|(nth, _)| *nth);
    Ok(counts.into_iter().map(|(_, count)| count).collect())
}

/// The key of the counts of `folders` on the page `snapshot` names, under
/// the `global` rules of the call (the snapshot binds the query, its root
/// and walk rules, and the rows the folders come from).
fn kept_key(
    snapshot: &str,
    global: &octocode_engine::search::walk::GlobalIgnore,
    folders: &[&Path],
) -> String {
    octocode_runtime_base::digest::json_sha256(&serde_json::json!([
        snapshot,
        format!("{global:?}"),
        folders
            .iter()
            .map(|folder| folder.to_string_lossy())
            .collect::<Vec<_>>(),
    ]))
}

/// The proof the counts of `folders` under the listing's `root` hold by:
/// each folder and every directory between it and `root` stamped (an entry
/// created, removed or renamed in one changes its stamp, a rule file or
/// repository marker created there too), the rule files present in each and
/// in `root`, the rule files outside the walk, and the repository markers at
/// and above `root`. `None` when a rule file is one no stamp can watch (a
/// link, another non-file, one the policy withholds), or a stamped entry
/// changed within the settle window: such counts are not kept.
fn proof(root: &Path, paths: &PathPolicy, folders: &[&Path]) -> Option<Proof> {
    let global = paths.global_ignore();
    let mut dirs = std::collections::BTreeSet::<&Path>::new();
    for folder in folders {
        for dir in folder.ancestors() {
            if dir == root || !dir.starts_with(root) || !dirs.insert(dir) {
                break;
            }
        }
    }
    let mut rules =
        octocode_engine::search::walk::external_ignore_inputs_with(root, global.clone());
    for dir in std::iter::once(root).chain(dirs.iter().copied()) {
        let inputs = directory_ignore_inputs_with(dir, root, global.clone(), |file| {
            paths.validate_read(file).is_ok()
        });
        if inputs.untracked {
            return None;
        }
        rules.extend(inputs.files);
        rules.extend(inputs.external);
    }
    let sources = dirs.into_iter().map(Path::to_path_buf).collect::<Vec<_>>();
    Watch {
        root,
        sources: &sources,
        rules: &rules,
        markers: &repository_markers(root),
    }
    .capture(Link::Itself, Some(octocode_engine::stamp::settle_clock()))
}

/// The entries directly in `folder` a listing of it would show, its ignored
/// entries decided by `rules` (the listing root's) when given.
fn held<Q: Listing>(
    q: &Q,
    folder: &Path,
    (paths, rules): (
        &PathPolicy,
        Option<&Arc<octocode_engine::search::walk::IgnoreRules>>,
    ),
    cancel: &dyn CancellationCheck,
) -> Option<usize> {
    let left = WalkLeft::new(paths, folder, q.default_excludes(), &[]);
    let policy = WalkPolicy {
        probe: FilterProbe::new(folder, &[], &[], None, None).ok()?,
        show_hidden: q.show_hidden(),
        filtered: false,
    };
    let scope = q.engine_options(folder);
    let native = octocode_engine::search::fs_query::query_file_system_under(
        FileSystemQueryOptions {
            path: folder.to_string_lossy().into_owned(),
            include_root: Some(false),
            recursive: Some(true),
            max_depth: Some(1),
            ignore: scope.ignore,
            exclude: scope.exclude,
            names_only: true,
            global_ignore: paths.global_ignore(),
            ..Default::default()
        },
        rules,
        &|path, file_type, visit| left.admit(&policy, path, file_type, visit),
        &|| cancel.check().is_err(),
    )
    .ok()?;
    Some(
        native
            .entries
            .iter()
            .filter(|entry| !entry.relative_path.is_empty())
            .count(),
    )
}

#[cfg(test)]
thread_local! {
    /// Folders this thread counted by walking them ([`held`]).
    static COUNT_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Folders this thread counted by walking them so far.
#[cfg(test)]
pub(super) fn count_walks() -> usize {
    COUNT_WALKS.with(std::cell::Cell::get)
}

/// A folder's entry text with `count` first among its fields.
fn with_count(text: &str, count: usize) -> String {
    match octocode_runtime_base::response::groups::entry_fields(text) {
        Some((name, fields)) => format!("{name} ({count}, {fields})"),
        None => format!("{text} ({count})"),
    }
}
