//! ghSearchCode query syntax.
use super::filters::Narrowed;
use crate::gh_shared::query::SearchTerms;
use octocode_contract_types::GhSearchCodeQuery;
use octocode_github::{quote_search_keyword, search_phrase};

/// The longest code search GitHub takes, in bytes (live 2026-12-12 on
/// BurntSushi/ripgrep and vercel/next.js: 1000 answered, 1001 refused as
/// "query exceeds max length", and 900 characters of 1654 bytes too).
pub(super) const SEARCH_BYTES: usize = 1000;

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
    /// GitHub matches paths without case, so this does too. The row's other
    /// names and extensions are judged here, since a second `filename:` would
    /// widen the search to either.
    pub(super) fn keeps(self, query: &GhSearchCodeQuery, hit: &str) -> bool {
        let (Self::File, Some(path)) = (self, query.path.as_deref()) else {
            return true;
        };
        let hit = hit.trim_matches('/').to_lowercase();
        let name = hit.rsplit('/').next().unwrap_or(&hit);
        let extension = name.rsplit_once('.').map(|(_, extension)| extension);
        hit == path.trim_matches('/').to_lowercase()
            && query
                .name_contains
                .as_ref()
                .is_none_or(|part| name.contains(&part.to_lowercase()))
            && (query.extensions.is_empty()
                || query
                    .extensions
                    .iter()
                    .any(|asked| extension == Some(asked.to_lowercase().as_str())))
    }
}

/// The search query; `extension` narrows a multi-extension query to one of
/// them; `path_as` says what `path` names.
#[cfg(test)]
pub(super) fn code(query: &GhSearchCodeQuery, extension: Option<&str>, path_as: PathAs) -> String {
    scoped(query, extension, None, path_as)
}

/// The entry that excludes the one after it (`["hyperlink", "NOT", "osc8"]`):
/// the form [`super::spelled::read`] writes an exclusion in, so a page's next
/// call asks the same search.
pub(super) const EXCLUDES: &str = "NOT";

/// The row's keywords as the terms every hit holds and the terms none does.
pub(super) fn terms(query: &GhSearchCodeQuery) -> (Vec<&str>, Vec<&str>) {
    let (mut wanted, mut excluded) = (Vec::new(), Vec::new());
    let mut keywords = query.keywords.iter().map(|keyword| keyword.as_str());
    while let Some(keyword) = keywords.next() {
        match (keyword.trim() == EXCLUDES).then(|| keywords.next()) {
            Some(Some(term)) => excluded.push(term),
            _ => wanted.push(keyword),
        }
    }
    (wanted, excluded)
}

/// The terms every hit holds ([`terms`]).
pub(super) fn wanted(query: &GhSearchCodeQuery) -> Vec<&str> {
    terms(query).0
}

/// `matchString`'s alternatives, in order: GitHub code search has no OR
/// (live 2026-12-04: `a OR b` answered as `a AND b`), so each is its own
/// search beside every keyword ([`scopes`]).
pub(super) fn alternatives(query: &GhSearchCodeQuery) -> Vec<&str> {
    let mut unique: Vec<&str> = Vec::new();
    for term in query
        .match_string
        .iter()
        .flat_map(|terms| terms.iter())
        .map(|term| term.as_str())
        .filter(|term| !term.trim().is_empty())
    {
        // Both the GitHub index and the hit-line matcher ignore ASCII
        // case. Keep the first spelling for requests and follow-up reads.
        if !unique.iter().any(|seen| seen.eq_ignore_ascii_case(term)) {
            unique.push(term);
        }
    }
    unique
}

/// How a page is asked of GitHub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    /// One search for every extension the row names: GitHub lists a file any
    /// of a repeated `extension:` names ([`super::filters::Narrowed`]).
    First,
    /// The same page in another form, asked when [`Ask::First`] found
    /// nothing: the terms in their other order
    /// ([`Spelling::Second`](octocode_github::Spelling)), and each extension
    /// a search of its own, since a host that reads repeated qualifiers as
    /// all of them finds nothing for two.
    Again,
}

/// The searches one merged page runs, each `(extension, alternative)`: one
/// per `matchString` alternative, and for [`Ask::Again`] one per extension
/// when there are several.
pub(super) fn scopes(query: &GhSearchCodeQuery, ask: Ask) -> Vec<(Option<&str>, Option<&str>)> {
    let extensions = match ask {
        Ask::First => Vec::new(),
        Ask::Again => Narrowed::of(query).extensions,
    };
    let by_extension: Vec<Option<&str>> = match extensions.as_slice() {
        [_, _, ..] => extensions.into_iter().map(Some).collect(),
        _ => vec![None],
    };
    let alternatives = alternatives(query);
    // A AND (A OR B) is A. Retain the alternatives in the line
    // matcher so a hit still shows B beside the required evidence.
    let implied = !alternatives.is_empty()
        && wanted(query).iter().any(|term| {
            alternatives
                .iter()
                .any(|alt| alt.eq_ignore_ascii_case(term))
        });
    let by_alternative: Vec<Option<&str>> = if alternatives.is_empty() || implied {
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
/// `matchString` entry, searched beside every keyword. It is told all the
/// globs state that fits [`SEARCH_BYTES`].
pub(super) fn scoped(
    query: &GhSearchCodeQuery,
    extension: Option<&str>,
    alternative: Option<&str>,
    path_as: PathAs,
) -> String {
    let told = |narrowed| told(query, extension, alternative, path_as, narrowed);
    let forms = match path_as {
        PathAs::Folder => Narrowed::forms(query),
        // The one file is judged by its own path ([`PathAs::keeps`]).
        PathAs::File => return told(Narrowed::default()),
    };
    let mut search = String::new();
    for narrowed in forms {
        search = told(narrowed);
        if search.len() <= SEARCH_BYTES {
            break;
        }
    }
    search
}

/// [`scoped`], told what `narrowed` holds.
fn told(
    query: &GhSearchCodeQuery,
    extension: Option<&str>,
    alternative: Option<&str>,
    path_as: PathAs,
    narrowed: Narrowed<'_>,
) -> String {
    let GhSearchCodeQuery {
        owner,
        repo,
        path,
        name_contains,
        match_in,
        ..
    } = query;
    let (wanted, excluded) = self::terms(query);
    let mut terms = SearchTerms::new(wanted.into_iter().chain(alternative));
    // GitHub's code search leaves out the files that hold a term after `NOT`
    // (live 2026-12-12: vercel/swr holds useState in 54 files, 21 of them
    // beside useEffect and 33 NOT; BurntSushi/ripgrep adds up the same way).
    for term in excluded {
        let term = quote_search_keyword(term);
        if !term.is_empty() {
            terms.push(format!("{EXCLUDES} {term}"));
        }
    }
    if let (PathAs::Folder, Some(part)) = (path_as, name_contains) {
        push_path(&mut terms, "filename", part.as_str());
    }
    for name in narrowed.names {
        push_path(&mut terms, "filename", name);
    }
    match extension {
        Some(extension) => terms.text("extension", Some(extension)),
        None => {
            for extension in narrowed.extensions {
                terms.text("extension", Some(extension));
            }
        }
    }
    // A folder `path` is a directory prefix; a dotted segment such as
    // `types/lodash.merge` stays one, never split into a `filename:`.
    let within = path.as_deref().map_or("", |path| path.trim_matches('/'));
    match (path_as, path.as_deref()) {
        (PathAs::Folder, _) if !narrowed.folders.is_empty() => {
            for folder in &narrowed.folders {
                let below = [within, folder].join("/");
                push_path(&mut terms, "path", below.trim_matches('/'));
            }
        }
        (PathAs::Folder, Some(path)) => push_path(&mut terms, "path", path),
        (PathAs::Folder, None) | (PathAs::File, None) => {}
        (PathAs::File, Some(_)) => {
            push_path(&mut terms, "filename", within);
            match within.rsplit_once('/') {
                Some((parent, _)) => push_path(&mut terms, "path", parent),
                None => terms.push("path:/".to_owned()),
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

/// A `qualifier:` holding a repository path or file name, always quoted:
/// unquoted, GitHub cannot parse a name such as `+page.svelte` (HTTP 422),
/// and quoted it matches the same files, parts of a name included (live
/// 2026-12-12 on sveltejs/kit and BurntSushi/ripgrep).
fn push_path(terms: &mut SearchTerms, qualifier: &str, path: &str) {
    let value = search_phrase(path);
    if !value.is_empty() {
        terms.push(format!("{qualifier}:{value}"));
    }
}

#[cfg(test)]
mod tests;
