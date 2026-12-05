//! ghSearchCode query syntax.
use crate::gh_shared::query::SearchTerms;
use octocode_contract_types::GhSearchCodeQuery;
use octocode_github::{qualifier_value, search_phrase};

/// What `path` names in the search. GitHub's `path:` qualifier matches a
/// directory prefix and never a file's own path; `filename:` given the full
/// path matches files whose path ends with it, so a file is that qualifier
/// under its parent directory (`path:/` for the root).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PathAs {
    Folder,
    File,
}

impl PathAs {
    /// Whether a hit is the file a `File` scope names: `filename:` matches a
    /// path suffix, so a deeper path that ends the same way is another file.
    /// GitHub matches paths without case, so this does too.
    pub(super) fn keeps(self, query: &GhSearchCodeQuery, hit: &str) -> bool {
        match (self, query.path.as_deref()) {
            (Self::File, Some(path)) => {
                hit.trim_matches('/').to_lowercase() == path.trim_matches('/').to_lowercase()
            }
            _ => true,
        }
    }
}

/// The search query; `extension` narrows a multi-extension query to one of
/// them (GitHub ANDs repeated `extension:` qualifiers); `path_as` says what
/// `path` names.
#[cfg(test)]
pub(super) fn code(query: &GhSearchCodeQuery, extension: Option<&str>, path_as: PathAs) -> String {
    scoped(query, extension, None, path_as)
}

/// `matchString`'s alternatives, in order: GitHub code search has no OR
/// (live 2026-12-04: `a OR b` answered as `a AND b`), so each is its own
/// search beside every keyword ([`scopes`]).
pub(super) fn alternatives(query: &GhSearchCodeQuery) -> Vec<&str> {
    query
        .match_string
        .iter()
        .flat_map(|terms| terms.iter())
        .map(|term| term.as_str())
        .filter(|term| !term.trim().is_empty())
        .collect()
}

/// The searches one merged page runs, each `(extension, alternative)`: one
/// per searched extension when there are several
/// ([`super::filters::search_extensions`]; one is a qualifier of every
/// search), times one per `matchString` alternative.
pub(super) fn scopes(query: &GhSearchCodeQuery) -> Vec<(Option<&str>, Option<&str>)> {
    let extensions = super::filters::search_extensions(query);
    let by_extension: Vec<Option<&str>> = match extensions.as_slice() {
        [_, _, ..] => extensions.into_iter().map(Some).collect(),
        _ => vec![None],
    };
    let alternatives = alternatives(query);
    let by_alternative: Vec<Option<&str>> = if alternatives.is_empty() {
        vec![None]
    } else {
        alternatives.into_iter().map(Some).collect()
    };
    by_alternative
        .into_iter()
        .flat_map(|alternative| {
            by_extension
                .iter()
                .map(move |&extension| (extension, alternative))
        })
        .collect()
}

/// The search query (`extension` narrows a multi-extension query to one of
/// them; `path_as` says what `path` names) with `alternative`, one
/// `matchString` entry, searched beside every keyword.
pub(super) fn scoped(
    query: &GhSearchCodeQuery,
    extension: Option<&str>,
    alternative: Option<&str>,
    path_as: PathAs,
) -> String {
    let GhSearchCodeQuery {
        keywords,
        owner,
        repo,
        path,
        name_contains,
        match_in,
        ..
    } = query;
    let mut terms = SearchTerms::new(
        keywords
            .iter()
            .map(|keyword| keyword.as_str())
            .chain(alternative),
    );
    // A folder `path` is a directory prefix; a dotted segment such as
    // `types/lodash.merge` stays one, never split into a `filename:`.
    terms.text(
        "filename",
        name_contains.as_ref().map(|value| value.as_str()),
    );
    match extension {
        Some(extension) => terms.text("extension", Some(extension)),
        None => {
            for extension in super::filters::search_extensions(query) {
                terms.text("extension", Some(extension));
            }
        }
    }
    if let Some(path) = path.as_deref() {
        match path_as {
            PathAs::Folder => push_path(&mut terms, "path", path),
            PathAs::File => {
                let file = path.trim_matches('/');
                push_path(&mut terms, "filename", file);
                match file.rsplit_once('/') {
                    Some((parent, _)) => push_path(&mut terms, "path", parent),
                    None => terms.push("path:/".to_owned()),
                }
            }
        }
    }
    // testCode "exclude": the root test folders, left out by the search
    // itself ([`super::filters::excluded_test_folders`]).
    let base = match path_as {
        PathAs::Folder => Some(path.as_deref().map_or("", String::as_str)),
        PathAs::File => None,
    };
    if let Some(base) = base {
        for folder in super::filters::excluded_test_folders(query, Some(base)) {
            push_path(&mut terms, "-path", &folder);
        }
    }
    terms.scope(Some(owner.as_str()), repo.as_deref().map(String::as_str));
    let locations = match_in
        .iter()
        .map(|location| match location {
            octocode_contract_types::GhSearchCodeQueryMatchInItem::Content => "file",
            octocode_contract_types::GhSearchCodeQueryMatchInItem::Path => "path",
        })
        .collect::<Vec<_>>()
        .join(",");
    terms.text("in", Some(&locations));
    terms.finish()
}

/// A `qualifier:` holding a repository path, quoted when it has a separator.
fn push_path(terms: &mut SearchTerms, qualifier: &str, path: &str) {
    let value = if path.contains('/') || path.contains('@') {
        search_phrase(path)
    } else {
        qualifier_value(path)
    };
    if !value.is_empty() {
        terms.push(format!("{qualifier}:{value}"));
    }
}

#[cfg(test)]
mod tests;
