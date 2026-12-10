//! ghSearchCode's path filters: `include` and `exclude`, the local walks'
//! one glob dialect ([`octocode_engine::search::glob`]) read relative to the
//! row's `path`, and `testCode`, the engine's one test-path rule
//! ([`octocode_engine::text::test_paths::is_test_path`]). Every file GitHub
//! returns is judged here, so a page lists exactly the files the filters
//! keep. The search is sent only what says the same thing exactly:
//! `include` globs that are all `*.<ext>` search as `extension:` (GitHub's
//! extension match ignores case, so it returns a superset that the globs
//! then judge), and testCode `"exclude"` leaves out the `test/` and
//! `tests/` folders at the searched root (`-path:` is anchored at the root
//! and matches whole segments in any case, live 2026-12-04 on pallets/flask,
//! vitejs/vite and pytest-dev/pytest; every file under them is test code by
//! the rule). An `exclude` of `*.<ext>` is not sent as `-extension:`: that
//! would also drop `X.EXT`, which the glob keeps.
use octocode_contract_types::{GhSearchCodeQuery, TestCode};
use octocode_engine::search::glob::Globs;
use octocode_engine::text::test_paths::is_test_path;
use octocode_github::{ProviderError, ProviderErrorKind};
use std::path::{Path, PathBuf};

/// A base no repository path names: the globs compile against it and every
/// candidate is joined to it, so no file system is read.
const BASE: &str = "/octocode-search-base";

/// The root folders testCode `"exclude"` leaves out in the search itself:
/// each a [`TEST_DIRECTORIES`](octocode_engine::text::test_paths) name, so
/// every file below one is test code.
const SEARCH_TEST_FOLDERS: [&str; 2] = ["test", "tests"];

/// The filter that left a file out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Filter {
    Include,
    Exclude,
    TestCode,
}

/// How many returned files each filter left out, each file by the first
/// filter that drops it (`include`, then `exclude`, then `testCode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct LeftOut {
    pub(super) include: usize,
    pub(super) exclude: usize,
    pub(super) test_code: usize,
}

impl LeftOut {
    pub(super) fn count(&mut self, filter: Filter) {
        match filter {
            Filter::Include => self.include += 1,
            Filter::Exclude => self.exclude += 1,
            Filter::TestCode => self.test_code += 1,
        }
    }

    pub(super) fn total(self) -> usize {
        self.include + self.exclude + self.test_code
    }
}

/// A row's compiled path filters.
pub(super) struct PathFilters {
    globs: Option<Globs>,
    /// The folder globs are read below (`path`, trimmed; `""`: the root).
    base: String,
    test_code: Option<TestCode>,
}

impl PathFilters {
    /// The row's filters; a glob that does not compile is the caller's
    /// mistake, refused before any search is sent.
    pub(super) fn of(query: &GhSearchCodeQuery) -> Result<Self, ProviderError> {
        let globs = if query.include.is_empty() && query.exclude.is_empty() {
            None
        } else {
            Some(
                octocode_engine::search::glob::compile(
                    Path::new(BASE),
                    &query.include,
                    &query.exclude,
                )
                .map_err(|error| {
                    ProviderError::new(ProviderErrorKind::Validation, error.to_string())
                })?,
            )
        };
        Ok(Self {
            globs,
            base: query
                .path
                .as_deref()
                .map_or("", |path| path.trim_matches('/'))
                .to_owned(),
            test_code: query.test_code.filter(|scope| *scope != TestCode::Include),
        })
    }

    /// Whether no filter is set: every file is kept.
    pub(super) fn is_empty(&self) -> bool {
        self.globs.is_none() && self.test_code.is_none()
    }

    /// The filter that leaves the file at `path` (repo-relative) out, the
    /// first of `include`, `exclude` and `testCode`; `None` keeps it. An
    /// include glob must match the file itself, and an exclude glob matching
    /// it or a folder above it drops it, as a walk never enters an excluded
    /// folder.
    pub(super) fn leaves_out(&self, path: &str) -> Option<Filter> {
        if let Some(globs) = &self.globs {
            let below = self.below(path);
            if !globs.includes(&below, false) {
                return Some(Filter::Include);
            }
            let excluded = below
                .ancestors()
                .take_while(|folder| *folder != Path::new(BASE))
                .enumerate()
                .any(|(at, entry)| globs.excludes(entry, at > 0));
            if excluded {
                return Some(Filter::Exclude);
            }
        }
        match self.test_code {
            Some(TestCode::Exclude) if is_test_path(path) => Some(Filter::TestCode),
            Some(TestCode::Only) if !is_test_path(path) => Some(Filter::TestCode),
            _ => None,
        }
    }

    /// `path` as the globs read it: below [`PathFilters::base`] when it lies
    /// there, joined to [`BASE`].
    fn below(&self, path: &str) -> PathBuf {
        let path = path.trim_matches('/');
        let relative = if self.base.is_empty() {
            path
        } else {
            path.strip_prefix(self.base.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
                .unwrap_or(path)
        };
        Path::new(BASE).join(relative)
    }
}

/// The extensions the row searches: `extensions`, else the extensions of
/// `include` globs that are all `*.<ext>` (each a separate search, as
/// `extensions` are), else none.
pub(super) fn search_extensions(query: &GhSearchCodeQuery) -> Vec<&str> {
    if !query.extensions.is_empty() {
        return query
            .extensions
            .iter()
            .map(|extension| extension.as_str())
            .collect();
    }
    let extensions = query
        .include
        .iter()
        .map(|glob| glob_extension(glob))
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default();
    let mut distinct = Vec::new();
    for extension in extensions {
        if !distinct.contains(&extension) {
            distinct.push(extension);
        }
    }
    distinct
}

/// The `<ext>` of a `*.<ext>` glob: a bare suffix of word characters.
fn glob_extension(glob: &str) -> Option<&str> {
    let extension = glob.strip_prefix("*.")?;
    (!extension.is_empty()
        && extension
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
    .then_some(extension)
}

/// The folders the search itself leaves out for testCode `"exclude"`, each
/// below the searched folder (`base`, `""`: the repository root).
pub(super) fn excluded_test_folders(query: &GhSearchCodeQuery, base: Option<&str>) -> Vec<String> {
    if query.test_code != Some(TestCode::Exclude) {
        return Vec::new();
    }
    let base = base.map_or("", |base| base.trim_matches('/'));
    SEARCH_TEST_FOLDERS
        .iter()
        .map(|folder| {
            if base.is_empty() {
                (*folder).to_owned()
            } else {
                format!("{base}/{folder}")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
