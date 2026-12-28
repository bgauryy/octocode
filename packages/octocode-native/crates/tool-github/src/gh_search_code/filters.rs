//! ghSearchCode's path filters: `include` and `exclude`, the local walks'
//! one glob dialect ([`octocode_engine::search::glob`]) read relative to the
//! row's `path` like `pathRegex`, and `testCode`, the engine's one test-path rule
//! ([`octocode_engine::text::test_paths::is_test_path`]). Every file GitHub
//! returns is judged here, so a page lists exactly the files the filters
//! keep. The search is sent what every kept file meets ([`Narrowed`]), so
//! its pages hold fewer files the filters then drop: the file names, folders
//! and extensions the `include` globs state. testCode `"exclude"` leaves out
//! the `test/` and
//! `tests/` folders at the searched root (`-path:` is anchored at the root
//! and matches whole segments in any case, live 2026-12-04 on pallets/flask,
//! vitejs/vite and pytest-dev/pytest; every file under them is test code by
//! the rule). An `exclude` of `*.<ext>` is not sent as `-extension:`: that
//! would also drop `X.EXT`, which the glob keeps.
use crate::include_globs::IncludeGlobs;
use octocode_contract_types::{GhSearchCodeQuery, TestCode};
use octocode_engine::search::glob::{self, Globs};
use octocode_engine::search::path_regex::PathRegex;
use octocode_engine::text::test_paths::is_test_path;
use octocode_github::{ProviderError, ProviderErrorKind};
use std::path::Path;

/// A base no repository path names: the `exclude` globs compile against it and
/// every candidate is joined to it, so no file system is read.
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
    PathRegex,
    TestCode,
}

/// How many returned files each filter left out, each file by the first
/// filter that drops it (`include`, `exclude`, `pathRegex`, then `testCode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct LeftOut {
    pub(super) include: usize,
    pub(super) exclude: usize,
    pub(super) path_regex: usize,
    pub(super) test_code: usize,
}

impl LeftOut {
    pub(super) fn count(&mut self, filter: Filter) {
        match filter {
            Filter::Include => self.include += 1,
            Filter::Exclude => self.exclude += 1,
            Filter::PathRegex => self.path_regex += 1,
            Filter::TestCode => self.test_code += 1,
        }
    }

    pub(super) fn total(self) -> usize {
        self.include + self.exclude + self.path_regex + self.test_code
    }
}

/// A row's compiled path filters.
pub(super) struct PathFilters {
    include: Option<IncludeGlobs>,
    exclude: Option<Globs>,
    path_regex: PathRegex,
    /// The folder globs are read below (`path`, trimmed; `""`: the root).
    base: String,
    test_code: Option<TestCode>,
}

impl PathFilters {
    /// The row's filters; a pattern that does not compile is the caller's
    /// mistake, refused before any search is sent.
    pub(super) fn of(query: &GhSearchCodeQuery) -> Result<Self, ProviderError> {
        let refused = |message| ProviderError::new(ProviderErrorKind::Validation, message);
        let include = (!query.include.is_empty())
            .then(|| IncludeGlobs::new(query.include.iter().map(String::as_str)))
            .transpose()
            .map_err(|error| refused(error.to_string()))?;
        let exclude = (!query.exclude.is_empty())
            .then(|| glob::compile(Path::new(BASE), &[], &query.exclude))
            .transpose()
            .map_err(|error| refused(error.to_string()))?;
        Ok(Self {
            include,
            exclude,
            path_regex: PathRegex::compile(query.path_regex.as_deref().map(String::as_str))
                .map_err(|error| refused(error.to_string()))?,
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
        self.include.is_none()
            && self.exclude.is_none()
            && self.path_regex.is_empty()
            && self.test_code.is_none()
    }

    /// The filter that leaves the file at `path` (repo-relative) out, the
    /// first of `include`, `exclude`, `pathRegex` and `testCode`; `None` keeps it. An
    /// include glob must match the file itself or name a folder above it
    /// (`src/`), and an exclude glob matching it or a folder above it drops
    /// it, as a walk never enters an excluded folder.
    pub(super) fn leaves_out(&self, path: &str) -> Option<Filter> {
        let below = self.below(path);
        if let Some(include) = &self.include
            && !include.matches_file(below)
        {
            return Some(Filter::Include);
        }
        if let Some(globs) = &self.exclude {
            let below = Path::new(BASE).join(below);
            let excluded = below
                .ancestors()
                .take_while(|folder| *folder != Path::new(BASE))
                .enumerate()
                .any(|(at, entry)| globs.excludes(entry, at > 0));
            if excluded {
                return Some(Filter::Exclude);
            }
        }
        if !self.path_regex.matches(below) {
            return Some(Filter::PathRegex);
        }
        match self.test_code {
            Some(TestCode::Exclude) if is_test_path(path) => Some(Filter::TestCode),
            Some(TestCode::Only) if !is_test_path(path) => Some(Filter::TestCode),
            _ => None,
        }
    }

    /// `path` as the globs read it: below [`PathFilters::base`] when it lies
    /// there.
    fn below<'a>(&self, path: &'a str) -> &'a str {
        let path = path.trim_matches('/');
        if self.base.is_empty() {
            path
        } else {
            path.strip_prefix(self.base.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
                .unwrap_or(path)
        }
    }
}

/// What the search is told of the files the row's `extensions` and `include`
/// keep. GitHub lists a file that meets any value of one repeated qualifier
/// and all of the different ones (live 2026-12-12 on BurntSushi/ripgrep and
/// vercel/next.js: `extension:rs` 46 files, `extension:toml` 12, both 58;
/// `path:` and `filename:` alike), in any case of a name. So a list is
/// stated only when each `include` glob gives a value for it: the files
/// GitHub returns then hold every file the globs keep.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Narrowed<'a> {
    /// The row's `extensions`, else the ones the globs end in; none beside
    /// `names`, which state them.
    pub(super) extensions: Vec<&'a str>,
    /// Folders below the row's `path`.
    pub(super) folders: Vec<String>,
    pub(super) names: Vec<&'a str>,
}

impl<'a> Narrowed<'a> {
    /// The forms a search can be told, from all the globs state down to the
    /// row's own `extensions`: a search too long in one form is sent in the
    /// next ([`super::query::SEARCH_BYTES`]). Each hit is judged by the
    /// globs, so a looser form lists the same files.
    pub(super) fn forms(query: &'a GhSearchCodeQuery) -> [Self; 3] {
        let own: Vec<&str> = query.extensions.iter().map(|e| e.as_str()).collect();
        let stated = match own.as_slice() {
            [] => stated(query.include.iter().map(|glob| glob_extensions(glob))),
            _ => own.clone(),
        };
        let told = |extensions| Self {
            extensions,
            ..Self::default()
        };
        [Self::of(query), told(stated), told(own)]
    }

    pub(super) fn of(query: &'a GhSearchCodeQuery) -> Self {
        let include = || query.include.iter().map(String::as_str);
        // A name the row asks for is its own `filename:`, which a file must
        // meet as well as the globs.
        let names = match query.name_contains {
            Some(_) => Vec::new(),
            None => stated(include().map(|glob| glob_name(glob).map(|name| vec![name]))),
        };
        let extensions = if query.extensions.is_empty() {
            match names.as_slice() {
                [] => stated(include().map(glob_extensions)),
                _ => Vec::new(),
            }
        } else {
            let sent = query.extensions.iter();
            sent.map(|extension| extension.as_str()).collect()
        };
        Self {
            extensions,
            folders: stated(include().map(|glob| glob_folder(glob).map(|folder| vec![folder]))),
            names,
        }
    }
}

/// The distinct values of `globs`, when each glob states some.
fn stated<T: PartialEq>(globs: impl Iterator<Item = Option<Vec<T>>>) -> Vec<T> {
    let mut distinct = Vec::new();
    let values = globs.collect::<Option<Vec<_>>>().unwrap_or_default();
    for value in values.into_iter().flatten() {
        if !distinct.contains(&value) {
            distinct.push(value);
        }
    }
    distinct
}

/// The name of the one file an `include` glob matches in each folder: its
/// last segment, read literally (`**/constants.ts`).
fn glob_name(glob: &str) -> Option<&str> {
    let name = glob.rsplit('/').next()?;
    (literal(glob, name) && !name.is_empty()).then_some(name)
}

/// The folder an `include` glob is anchored in, below the row's `path`: its
/// leading literal segments (`src/app` for `src/app/**/*.ts`). A glob with
/// no `/` before its end matches at any depth.
fn glob_folder(glob: &str) -> Option<String> {
    let path = glob.strip_prefix('/').unwrap_or(glob);
    let (folders, _) = path.trim_end_matches('/').rsplit_once('/')?;
    let folders: Vec<&str> = folders
        .split('/')
        .take_while(|segment| literal(glob, segment))
        .collect();
    (!folders.is_empty()
        && folders
            .iter()
            .all(|folder| !matches!(*folder, "" | "." | "..")))
    .then(|| folders.join("/"))
}

/// The extensions an `include` glob's files end in: `ts` for `*.ts` and
/// `src/**/*.test.ts`, `ts` and `tsx` for `*.{ts,tsx}`.
fn glob_extensions(glob: &str) -> Option<Vec<&str>> {
    let (stem, extension) = glob.rsplit('/').next()?.rsplit_once('.')?;
    let listed = extension
        .strip_prefix('{')
        .and_then(|list| list.strip_suffix('}'))
        .unwrap_or(extension);
    let extensions: Vec<&str> = listed.split(',').collect();
    let word = |extension: &&str| {
        !extension.is_empty()
            && extension
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    // A `{` the stem opens spans the dot: what follows is a part of a name.
    (!stem.is_empty()
        && !glob.starts_with(['!', '#'])
        && stem.matches('{').count() == stem.matches('}').count()
        && extensions.iter().all(word))
    .then_some(extensions)
}

/// Whether `part` of `glob` is read as its own characters.
fn literal(glob: &str, part: &str) -> bool {
    !glob.starts_with(['!', '#']) && !part.contains(['*', '?', '[', ']', '{', '}', '\\'])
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
