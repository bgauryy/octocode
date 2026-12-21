//! Changed-file selection: the path and status scope every
//! operation shares, and the `matchString` file filter.
use super::HistoryItemRequest;
use super::inventory::*;
use super::util::str_at;
use crate::gh_get_history_item::gh_get_history_item_query;
use serde_json::Value;

/// Changed-file selection shared by the provider scan and output shaping.
#[derive(Clone, Copy)]
pub(super) struct FileFilter<'a> {
    pub(super) needle: Option<&'a super::matcher::Matcher>,
    pub(super) scope: Option<&'a FileScope>,
}

/// A changed-file list through a read's filter.
pub(super) struct Filtered {
    /// The files the filter keeps, in order.
    pub(super) kept: Vec<Value>,
    /// In-scope files a patch search could not search
    /// ([`unsearched_files`]).
    pub(super) unsearched: Vec<UnsearchedFile>,
    /// In-scope files searched and dropped: no patch line holds the literal.
    pub(super) dropped: usize,
    /// Files in scope.
    pub(super) in_scope: usize,
}

/// One page of a changed-file list through a read's filter.
pub(super) struct FilteredPage {
    /// The page's files (provider-shaped), in order.
    pub(super) files: Vec<Value>,
    /// The page object.
    pub(super) page: Value,
    /// Files the filter kept across every loaded file.
    pub(super) kept: usize,
    /// In-scope files a patch search could not search.
    pub(super) unsearched: Vec<UnsearchedFile>,
    /// In-scope files searched and dropped.
    pub(super) dropped: usize,
    /// Files in scope.
    pub(super) in_scope: usize,
    /// Changed files loaded before the filter.
    pub(super) loaded: usize,
}

impl FileFilter<'_> {
    /// One file page for a commit, a comparison and a pull request alike:
    /// the filter runs over every loaded file first, then the page cuts the
    /// kept ones, so page N is the N-th page of files in scope (and, with a
    /// `matchString`, of files whose patch holds it). `patches`: the page
    /// shows patches, which sizes it.
    pub(super) fn page(
        &self,
        files: Vec<Value>,
        state: super::window::WindowState,
        query: &HistoryItemRequest,
        patches: bool,
    ) -> FilteredPage {
        let loaded = files.len();
        let Filtered {
            kept,
            unsearched,
            dropped,
            in_scope,
        } = self.apply(files);
        let count = kept.len();
        let (files, page) = state.paginate(
            kept,
            gh_get_history_item_query::page(query),
            Some(file_page_size(query, patches)),
        );
        FilteredPage {
            files,
            page,
            kept: count,
            unsearched,
            dropped,
            in_scope,
            loaded,
        }
    }

    /// Filter `files` once, for every file page (commit, comparison and pull
    /// request alike). A literal is searched in patches, so in-scope files
    /// without one are unsearched, whether the page shows patches or not.
    pub(super) fn apply(&self, files: Vec<Value>) -> Filtered {
        let unsearched = if self.needle.is_some() {
            unsearched_files(&files, self)
        } else {
            Vec::new()
        };
        let in_scope = files
            .iter()
            .filter(|file| self.scope.is_none_or(|scope| scope.matches(file)))
            .count();
        let kept = files
            .into_iter()
            .filter(|file| self.matches(file))
            .collect::<Vec<_>>();
        let dropped = in_scope.saturating_sub(kept.len() + unsearched.len());
        Filtered {
            kept,
            unsearched,
            dropped,
            in_scope,
        }
    }

    pub(super) fn is_trivial(&self) -> bool {
        self.needle.is_none() && self.scope.is_none()
    }
    /// In scope, and (with a needle) its patch holds the needle: a path
    /// alone never keeps a file, whose whole patch would answer nothing.
    pub(super) fn matches(&self, file: &Value) -> bool {
        self.scope.is_none_or(|scope| scope.matches(file))
            && self
                .needle
                .is_none_or(|n| str_at(file, "/patch").is_some_and(|v| n.matches(v)))
    }
}

/// A file scope (`filters`: the names of the filters it holds) that kept
/// some of the changed files: the item's `changedFileCount` counts them all.
pub(super) fn scope_kept_warning(filters: &str, kept: usize, loaded: usize) -> String {
    format!("{filters} kept {kept} of {loaded} changed files.")
}

/// `matchString` dropped `dropped` of `listed` `noun`s (changed files,
/// comments, reviews): none holds it in its `holder` (a patch line, a body).
pub(super) fn match_dropped_warning(
    dropped: usize,
    listed: usize,
    noun: &str,
    holder: &str,
) -> String {
    format!("matchString dropped {dropped} of {listed} {noun}: no {holder} holds it.")
}

/// A `matchString` that kept none of the listed changed files it could
/// search. It searches each file's diff text (never its path), so the
/// function context git prints after a hunk's `@@ … @@` counts as text: a
/// hit there is not a changed line. The terms are the caller's own and are
/// not echoed: a term can be part of a value the read redacted.
pub(super) fn match_removed_all_warning(listed: usize) -> String {
    format!(
        "matchString matched 0 of {listed} changed files (each file's diff text was searched, hunk-header context included)."
    )
}

/// A read's changed-file scope: the `include` globs (any-of) of a pull
/// request, a commit or a comparison, read from the repository root in the
/// local walks' dialect ([`crate::include_globs`]; a glob that names a
/// folder keeps the files below it), a path regex and file statuses.
pub(super) struct FileScope {
    paths: Option<crate::include_globs::IncludeGlobs>,
    regex: octocode_engine::search::path_regex::PathRegex,
    status: Vec<String>,
}

impl FileScope {
    /// The scope `query` names; `None` when it names none.
    pub(super) fn from_query(query: &HistoryItemRequest) -> Result<Option<Self>, String> {
        let include = gh_get_history_item_query::include_patterns(query);
        let paths = if include.is_empty() {
            None
        } else {
            Some(
                crate::include_globs::IncludeGlobs::new(include)
                    .map_err(|error| error.to_string())?,
            )
        };
        let regex = octocode_engine::search::path_regex::PathRegex::compile(
            gh_get_history_item_query::path_regex(query),
        )
        .map_err(|error| error.to_string())?;
        let status = gh_get_history_item_query::file_status(query);
        if paths.is_none() && regex.is_empty() && status.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            paths,
            regex,
            status,
        }))
    }

    /// A rename matches by its new or previous path.
    pub(super) fn matches(&self, file: &Value) -> bool {
        let status = str_at(file, "/status").unwrap_or("");
        (self.status.is_empty() || self.status.iter().any(|s| s == status))
            && self.matches_path(file)
    }

    /// On comparison commits only the path filters apply. Both tests must
    /// hold for the same name, even when a rename supplies two names.
    pub(super) fn matches_path(&self, file: &Value) -> bool {
        let accepts = |name: &str| {
            self.paths
                .as_ref()
                .is_none_or(|globs| globs.matches_file(name))
                && self.regex.matches(name)
        };
        accepts(str_at(file, "/filename").unwrap_or_default())
            || str_at(file, "/previous_filename").is_some_and(accepts)
    }
}

/// Paths of an actual change, in head then parent order. A rename's
/// previous name belongs only to the old revision.
#[derive(Clone, Copy)]
pub(super) enum Side {
    New,
    Old,
}

pub(super) fn change_paths(file: &Value) -> impl Iterator<Item = (&str, Side)> {
    let path = str_at(file, "/filename").unwrap_or_default();
    let previous = str_at(file, "/previous_filename").unwrap_or(path);
    let status = str_at(file, "/status");
    (status != Some("removed"))
        .then_some((path, Side::New))
        .into_iter()
        .chain((status != Some("added")).then_some((previous, Side::Old)))
}

/// One disclosure per file, even when a missing patch needs two searches.
pub(super) struct UnsearchedFile {
    pub(super) notice: String,
    pub(super) searches: Vec<(String, Side)>,
}

/// A missing or truncated patch can hide a deleted match, even on a
/// modified file. Search every existing side with the same matcher.
pub(super) fn unsearched_files(files: &[Value], filter: &FileFilter<'_>) -> Vec<UnsearchedFile> {
    let scope_only = FileFilter {
        needle: None,
        ..*filter
    };
    files
        .iter()
        .filter_map(|file| {
            if file.get("sha").and_then(Value::as_str).is_none() || !scope_only.matches(file) {
                return None;
            }
            let reason = if has_patch_text(file) {
                let gap = patch_gap(file)?;
                if filter.matches(file) {
                    return None;
                }
                gap
            } else {
                missing_patch_reason(file).filter(|r| *r != "binary")?
            };
            let path = str_at(file, "/filename")?;
            let searches = change_paths(file)
                .filter(|_| reason != WITHHELD)
                .map(|(path, side)| (path.to_owned(), side))
                .collect();
            Some(UnsearchedFile {
                notice: format!("!{reason} {path}"),
                searches,
            })
        })
        .collect()
}
