//! The entry count a folder at the listing's depth limit states (`name/ (n)`,
//! the form ghStructure gives a folder): how many entries a listing one level
//! deeper shows in it, by the listing's own walk rules (dot entries, ignore
//! rules, default excludes, the path policy) and not its name filters, so an
//! empty folder and a full one read apart without another call. Counted for
//! the rows a page may list, one shallow walk each, in a listing grouped by
//! directory (a rank lists each entry with its one ranked value instead).
use super::listing::Listing;
use super::probe::FilterProbe;
use super::rows::{EntryKind, Row};
use super::walk_policy::{WalkLeft, WalkPolicy};
use octocode_engine::types::FileSystemQueryOptions;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::response::result::ToolError;

/// Each of `rows` that is a folder at `q`'s depth limit, its page entry in
/// `entries` (the same order) with the count of what it holds as its first
/// field. A folder whose walk fails states no count: what it holds is unknown,
/// never none.
pub(super) fn counted<Q: Listing>(
    q: &Q,
    rows: &[Row],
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
    for (row, (_, text)) in rows.iter().zip(entries.iter_mut()) {
        if row.kind != EntryKind::Directory || row.path.split('/').count() != limit {
            continue;
        }
        cancel.check().map_err(ToolError::cancelled)?;
        if let Some(count) = held(q, &row.source, paths, cancel) {
            *text = with_count(text, count);
        }
    }
    Ok(())
}

/// The entries directly in `folder` a listing of it would show.
fn held<Q: Listing>(
    q: &Q,
    folder: &std::path::Path,
    paths: &PathPolicy,
    cancel: &dyn CancellationCheck,
) -> Option<usize> {
    let left = WalkLeft::new(paths, folder, q.default_excludes(), &[]);
    let policy = WalkPolicy {
        probe: FilterProbe::new(folder, &[], &[], None).ok()?,
        show_hidden: q.show_hidden(),
        filtered: false,
    };
    let scope = q.engine_options(folder);
    let native = octocode_engine::search::fs_query::query_file_system(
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

/// A folder's entry text with `count` first among its fields.
fn with_count(text: &str, count: usize) -> String {
    match octocode_runtime_base::response::groups::entry_fields(text) {
        Some((name, fields)) => format!("{name} ({count}, {fields})"),
        None => format!("{text} ({count})"),
    }
}
