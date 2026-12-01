//! The walker a search runs (overrides, types, depth) and the ignore and dot-entry rule it applies
//! itself.

use crate::error::{Error, ErrorKind, Result};
use crate::search::walk::{EntryRule, walk_builder};
use crate::types::IgnorePolicy;
use crate::types::{SearchSort, TextSearchOptions};
use ignore::WalkBuilder;
use ignore::overrides::Override;
use ignore::types::{Types, TypesBuilder};
use std::path::Path;
use std::time::SystemTime;

/// Build the walker with `-g` overrides and `-t` types, and the rule the
/// walk applies itself for ignored and dot entries (see [`EntryRule`]).
/// Results are sorted after parallel traversal to reproduce
/// `--sort`/`--sortr` deterministically.
pub(super) fn build_walk_builder(
    opts: &TextSearchOptions,
) -> Result<(WalkBuilder, Option<EntryRule>, Selection)> {
    let mut wb = walk_builder(
        Path::new(&opts.path),
        IgnorePolicy::ALL,
        // The public tool contract counts files in the root as maxDepth 0.
        opts.max_depth.map(|max_depth| max_depth as usize + 1),
    );

    let mut selection = Selection::default();
    let rule = EntryRule::of(
        Path::new(&opts.path),
        opts.ignore,
        opts.global_ignore.clone(),
    );
    if let Some(lang) = opts.lang_type.as_deref().filter(|l| !l.is_empty()) {
        let mut tb = TypesBuilder::new();
        tb.add_defaults();
        tb.select(lang);
        let types = tb
            .build()
            .map_err(|error| Error::with_kind(ErrorKind::InvalidInput, error.to_string()))?;
        wb.types(types.clone());
        selection.types = Some(types);
    }

    let has_globs = opts.include.as_ref().is_some_and(|v| !v.is_empty())
        || opts.exclude.as_ref().is_some_and(|v| !v.is_empty());
    if has_globs {
        let overrides = crate::search::glob::compile(
            Path::new(&opts.path),
            opts.include.as_deref().unwrap_or_default(),
            opts.exclude.as_deref().unwrap_or_default(),
        )?
        .overrides();
        wb.overrides(overrides.clone());
        selection.overrides = Some(overrides);
    }

    Ok((wb, rule, selection))
}

/// What the `ignore` walker drops inside itself, apart from the ignore and
/// dot rules the search applies: the include and exclude globs, and the
/// `language` type. A walk of its own applies it the way the walker does, so
/// what it drops is silent, as it is there.
#[derive(Clone, Default)]
pub(super) struct Selection {
    overrides: Option<Override>,
    types: Option<Types>,
}

impl Selection {
    /// Whether the walker drops the entry `path` before the search sees it:
    /// a glob that leaves it out, or, when no glob selects it, a type that
    /// does not hold it.
    pub(super) fn prunes(&self, path: &Path, is_dir: bool) -> bool {
        if let Some(overrides) = self.overrides.as_ref().filter(|o| !o.is_empty()) {
            let matched = overrides.matched(path, is_dir);
            if matched.is_ignore() {
                return true;
            }
            if matched.is_whitelist() {
                return false;
            }
        }
        self.types
            .as_ref()
            .filter(|types| !types.is_empty())
            .is_some_and(|types| types.matched(path, is_dir).is_ignore())
    }
}

pub(super) fn capture_sort_time(opts: &TextSearchOptions, path: &Path) -> Option<SystemTime> {
    match opts.sort {
        SearchSort::Modified => std::fs::symlink_metadata(path).ok()?.modified().ok(),
        SearchSort::Accessed => std::fs::symlink_metadata(path).ok()?.accessed().ok(),
        SearchSort::Created => std::fs::symlink_metadata(path).ok()?.created().ok(),
        SearchSort::Path | SearchSort::Traversal | SearchSort::MatchCount => None,
    }
}
