//! ghSearchCode leads: required reads of unlisted or unresolved hit lines, and an empty search's recovery.
use super::code_output::{requested_ref, row_repo};
use super::cut::Unlisted;
use octocode_contract_types::{
    CaseMode, GhCloneRepoQuery, GhGetFileContentQuery, GhGetFileContentQueryContentRanges,
    GhSearchCodeQuery, GhSearchCodeQueryMatchInItem, LocalFetchQueryContent0View, ReadProgress,
    ReadProgressUnit, RegexEngine, SourceLineRange,
};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::broaden::{Broaden, broaden};
use octocode_runtime_base::response::continuations::one_of;
use octocode_runtime_base::response::result::{Continuation, fresh_query_row, query_row};
use octocode_tools_shared::leads::gh_file_read::{Target, Terms, match_read, plain_read};
use serde_json::{Value, json};
use std::num::NonZeroU64;

fn context(query: &GhSearchCodeQuery) -> Option<(i64, i64)> {
    query
        .context_lines
        .as_ref()
        .map(|lines| (lines.before, lines.after))
}

/// Read source keyword lines when the provider result could not be resolved
/// to a locally scanned blob. A resolved blob lists every hit, or some of
/// them with the rest in its [`unlisted_read`]. The page offers the read in
/// a `readHits` call ([`super::page_facts::add_reads`]).
pub(super) fn hits_read(
    query: &GhSearchCodeQuery,
    row: &serde_json::Map<String, Value>,
    sha: &str,
) -> Option<GhGetFileContentQuery> {
    let path = row.get("path")?.as_str()?;
    let (owner, repo) = row_repo(query, row)?;
    let target = Target {
        owner,
        repo,
        path,
        reference: (!sha.is_empty())
            .then_some(sha)
            .or_else(|| requested_ref(query)),
    };
    match_read(&target, keyword_terms(query)?, context(query), false)
}

/// The read of the hit lines a cut row left unlisted ([`Unlisted`]): its
/// keywords as the listing matched them, with the query's context, inside
/// the line ranges the row's cut left, at the commit the lines were read
/// at. Only hits inside a range count there and their context stays inside
/// it, so it lists each line the row left exactly once.
pub(super) fn unlisted_read(
    query: &GhSearchCodeQuery,
    row: &serde_json::Map<String, Value>,
    sha: &str,
    unlisted: &Unlisted,
) -> Option<GhGetFileContentQuery> {
    let mut read = hits_read(query, row, sha)?;
    let GhGetFileContentQuery::ContentMatchString(matched) = &mut read else {
        return None;
    };
    matched.ranges = unlisted
        .ranges()
        .map(|(start, end)| {
            Some(SourceLineRange {
                start_line: NonZeroU64::new(u64::from(start))?,
                end_line: Some(NonZeroU64::new(u64::from(end))?),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(read)
}

/// A ghGetFileContent read of `path` at `commit` for the query's terms, as
/// the listing matches them: the check of a file the search could not scan.
pub(super) fn file_check_read(
    query: &GhSearchCodeQuery,
    path: &str,
    commit: &str,
) -> Option<Value> {
    let target = Target {
        owner: query.owner.as_str(),
        repo: query.repo.as_deref()?,
        path,
        reference: Some(commit),
    };
    let read = match_read(&target, keyword_terms(query)?, context(query), false)?;
    serde_json::to_value(read).ok()
}

/// The read of the `held` terms of a file that fails another of the row's
/// tests: what it does hold of what was asked. No held term is no lead.
pub(super) fn held_terms_read(
    query: &GhSearchCodeQuery,
    path: &str,
    commit: &str,
    held: &[String],
) -> Option<Value> {
    let target = Target {
        owner: query.owner.as_str(),
        repo: query.repo.as_deref()?,
        path,
        reference: Some(commit),
    };
    let terms = literal_terms(held.iter().map(String::as_str))?;
    let read = match_read(&target, terms, context(query), false)?;
    Some(Continuation::related_query(read).build())
}

/// The reads of the long lines a row lists windows of (`lines`, ascending),
/// one a line, at the commit the row was read at: a plain read of the
/// line's range that starts at the byte of the line its first window starts
/// at (`readProgress`), when known, else at the line, which ghGetFileContent
/// serves in byte pages to the line's end, so walking its pages reaches
/// every byte from the first hit on once.
pub(super) fn lines_read(
    query: &GhSearchCodeQuery,
    row: &serde_json::Map<String, Value>,
    sha: &str,
    lines: &[super::lines::Windowed],
) -> Vec<GhGetFileContentQuery> {
    let (Some(path), Some((owner, repo))) = (
        row.get("path").and_then(Value::as_str),
        row_repo(query, row),
    ) else {
        return Vec::new();
    };
    let reference = (!sha.is_empty())
        .then_some(sha)
        .or_else(|| requested_ref(query));
    lines
        .iter()
        .filter_map(|windowed| {
            let line = NonZeroU64::new(u64::from(windowed.line))?;
            Some(
                GhGetFileContentQueryContentRanges {
                    block: None,
                    owner: owner.try_into().ok()?,
                    path: path.try_into().ok()?,
                    ranges: vec![SourceLineRange {
                        start_line: line,
                        end_line: Some(line),
                    }],
                    read_progress: windowed.from.map(|from| ReadProgress {
                        offset: i64::try_from(from).unwrap_or(i64::MAX),
                        unit: ReadProgressUnit::Bytes,
                    }),
                    ref_: reference.map(TryInto::try_into).transpose().ok()?,
                    repo: repo.try_into().ok()?,
                    // The source's own bytes: a compact view is no line's text.
                    view: Some(LocalFetchQueryContent0View::Content),
                }
                .into(),
            )
        })
        .collect()
}

/// The query's keywords and `matchString` alternatives as the terms of a
/// ghGetFileContent read, matching the way the listing does: a line holding
/// any of them. `None` when the query has neither.
fn keyword_terms(query: &GhSearchCodeQuery) -> Option<Terms> {
    let wanted = super::query::wanted(query).into_iter();
    literal_terms(wanted.chain(super::query::alternatives(query)))
}

/// `terms` once each, as the listing matches them.
fn literal_terms<'a>(terms: impl Iterator<Item = &'a str>) -> Option<Terms> {
    let mut keywords: Vec<&str> = Vec::new();
    for term in terms.map(str::trim) {
        if !term.is_empty() && !keywords.contains(&term) {
            keywords.push(term);
        }
    }
    let max =
        octocode_runtime_base::contracts::query_limits::gh_get_file_content::MATCH_STRING_MAX_ITEMS;
    // The listing matched case-insensitively; smart case would turn an
    // uppercase keyword case-sensitive and miss counted hits.
    let case_mode = if keywords
        .iter()
        .any(|keyword| keyword.chars().any(char::is_uppercase))
    {
        CaseMode::Insensitive
    } else {
        CaseMode::Smart
    };
    let (terms, regex_engine) = match keywords.as_slice() {
        [] => return None,
        many if many.len() <= max => (
            many.iter().map(|keyword| (*keyword).to_owned()).collect(),
            RegexEngine::Literal,
        ),
        // More keywords than a matchString list holds: one escaped
        // alternation matches the same lines.
        many => (
            vec![
                many.iter()
                    .map(|keyword| regex::escape(keyword))
                    .collect::<Vec<_>>()
                    .join("|"),
            ],
            RegexEngine::Rust,
        ),
    };
    Some(Terms {
        terms,
        case_mode,
        regex_engine,
    })
}

/// The read of a file a `path` scope names: an empty search of that file
/// reads it for the keywords instead, since the index may not hold it (its
/// text when the search matched file contents).
pub(super) fn file_scope_read(query: &GhSearchCodeQuery, file: &str) -> Option<Value> {
    if super::filters::PathFilters::of(query)
        .ok()?
        .leaves_out(file)
        .is_some()
    {
        return None;
    }
    let target = Target {
        owner: query.owner.as_str(),
        repo: query.repo.as_deref()?,
        path: file,
        reference: requested_ref(query),
    };
    let terms = query
        .match_in
        .contains(&GhSearchCodeQueryMatchInItem::Content)
        .then(|| keyword_terms(query))
        .flatten();
    // No keyword is a plain read of the file's start.
    let read = match terms {
        Some(terms) => match_read(&target, terms, context(query), false)?,
        None => plain_read(&target)?,
    };
    Some(Continuation::related_query(read).build())
}

/// The ghStructure listing that checks an empty index answer at `folder`
/// (the row's folder, a file's parent, else `""`, the root), at the row's
/// ref, from the row's own values alone. A folder the row searched
/// (`searched`) is listed by what the row asked of a path: its `include`,
/// `exclude` and `testCode` (both tools read them by one rule, relative to
/// the listed path), and with no `include` the names it asked for
/// ([`name_globs`]), which list at every depth. A file's parent is listed as
/// it is: the file's own read checks the file. If generated names exceed
/// the listing contract, keep all filters the caller explicitly supplied.
pub(super) fn scope_listing(
    query: &GhSearchCodeQuery,
    folder: &str,
    searched: bool,
) -> Option<Value> {
    let repo = query.repo.as_deref()?;
    let mut listing = json!({
        "operation": "tree",
        "owner": query.owner.as_str(),
        "repo": repo.as_str(),
        "path": folder,
    });
    if let Some(reference) = requested_ref(query) {
        listing["ref"] = json!(reference);
    }
    if searched {
        if let Some(pattern) = &query.path_regex {
            listing["pathRegex"] = json!(pattern);
        }
        let include = if query.include.is_empty() {
            name_globs(query)
        } else {
            rebased_include(query, folder)
        };
        if !include.is_empty() {
            listing["include"] = json!(include);
        }
        if !query.exclude.is_empty() {
            listing["exclude"] = json!(query.exclude);
        }
        if let Some(test_code) = query.test_code {
            listing["testCode"] = json!(test_code);
        }
    }
    let valid = |row: &Value| {
        octocode_runtime_base::contracts::validate(
            ToolId::GhStructure.as_str(),
            json!({ "queries": [row] }),
        )
        .is_ok()
    };
    if !valid(&listing) {
        if !searched || !query.include.is_empty() {
            return None;
        }
        listing.as_object_mut()?.remove("include")?;
        if !valid(&listing) {
            return None;
        }
    }
    Some(Continuation::related(ToolId::GhStructure, listing).build())
}

/// The row's `include` globs as the listing of `folder` reads them: below the
/// folder, so a glob that restates it loses that prefix.
fn rebased_include(query: &GhSearchCodeQuery, folder: &str) -> Vec<String> {
    let include: Vec<&str> = query.include.iter().map(String::as_str).collect();
    crate::gh_shared::include_base::rebase_include(Some(folder), &include)
        .map_or_else(|| query.include.clone(), |(_, rebased)| rebased.globs)
}

/// The hint for an empty search whose `include` globs restate its `path`, as
/// the listing of that folder reads them; `None` when none does.
pub(super) fn restated_include_hint(query: &GhSearchCodeQuery) -> Option<String> {
    let include: Vec<&str> = query.include.iter().map(String::as_str).collect();
    let path = query.path.as_deref().map(String::as_str)?;
    // A file's path lists its parent, whose globs the row never asked of.
    if super::code_output::file_scope(path).is_some() {
        return None;
    }
    crate::gh_shared::include_base::rebase_include(Some(path), &include)
        .map(|(root, rebased)| rebased.hint(&root))
}

/// The file names a row asked for, as `include` globs that match at any
/// depth: its `nameContains` and, for a search of paths alone, each keyword
/// that names a path (not code), each a substring, each with every
/// extension the row names. Extensions alone list files of those types
/// at any depth. Globs are ORed, so a listing of several names lists each
/// one's files.
fn name_globs(query: &GhSearchCodeQuery) -> Vec<String> {
    let paths_alone = !query
        .match_in
        .contains(&GhSearchCodeQueryMatchInItem::Content);
    let keywords = if paths_alone && !super::code_output::path_mode_given_code(query) {
        super::query::wanted(query)
    } else {
        Vec::new()
    };
    let mut names: Vec<String> = Vec::new();
    for name in query
        .name_contains
        .iter()
        .map(|name| name.as_str())
        .chain(keywords)
    {
        let name = name.trim().trim_matches('/');
        if name.is_empty() {
            continue;
        }
        let literal = octocode_engine::search::glob::literal(name);
        // A glob with a `/` reads the path below the listed one: `**/`
        // keeps it at any depth, as one without a `/` is.
        let glob = if name.contains('/') {
            format!("**/*{literal}*")
        } else {
            format!("*{literal}*")
        };
        if !names.contains(&glob) {
            names.push(glob);
        }
    }
    if query.extensions.is_empty() {
        return names;
    }
    if names.is_empty() {
        names.push("*".into());
    }
    let extensions: Vec<_> = query
        .extensions
        .iter()
        .map(|extension| extension_glob(extension.as_str()))
        .collect();
    names
        .iter()
        .flat_map(|name| {
            extensions
                .iter()
                .map(move |extension| format!("{name}.{extension}"))
        })
        .collect()
}

/// GitHub checks extensions without case while tree globs match exact case.
fn extension_glob(extension: &str) -> String {
    let mut glob = String::new();
    for ch in octocode_engine::search::glob::literal(extension).chars() {
        if ch.is_ascii_alphabetic() {
            glob.extend(['[', ch.to_ascii_lowercase(), ch.to_ascii_uppercase(), ']']);
        } else {
            glob.push(ch);
        }
    }
    glob
}

/// Path-bounded shallow/sparse clone lead at an unsearched non-default `ref`
/// (filtered by runtime availability when `ghCloneRepo` is disabled; never
/// emitted without a `path` bound).
pub(super) fn unsearched_ref_clone(
    query: &GhSearchCodeQuery,
    reference_override: Option<&str>,
) -> Option<Value> {
    let reference = reference_override.or_else(|| requested_ref(query))?;
    let dir = scope_path(query)?;
    clone_of(query, Some(reference), Some(dir))
}

/// The row's `path` as a repository path, when it names one below the root.
fn scope_path(query: &GhSearchCodeQuery) -> Option<&str> {
    query
        .path
        .as_deref()
        .map(|path| path.as_str().trim_matches('/'))
        .filter(|path| !path.is_empty())
}

/// The clone of the row's repository at `reference` (`None`: its default
/// branch), holding `dir` (`None`: the whole tree).
fn clone_of(
    query: &GhSearchCodeQuery,
    reference: Option<&str>,
    dir: Option<&str>,
) -> Option<Value> {
    let mut raw = json!({
        "owner": query.owner.as_str(),
        "repo": query.repo.as_deref()?,
    });
    if let Some(reference) = reference {
        raw["ref"] = json!(reference);
    }
    if let Some(dir) = dir {
        raw["paths"] = json!([dir]);
    }
    let clone = octocode_runtime_base::response::result::wire_query::<GhCloneRepoQuery>(raw)?;
    Some(Continuation::related_query(clone).build())
}

/// What follows the clone of a refused search's files: the field its reply
/// returns them at.
const SEARCH_CLONE_HINT: &str = "A public repository needs no token here: run the related call, then search its `path` with localSearch.";

/// What follows the listing that writes a refused search's files.
const SEARCH_WRITTEN_HINT: &str = "A public repository needs no token here: run the related call, then search its `location.path` with localSearch.";

/// What follows the listing of the files a refused search covered.
const READ_LISTED_HINT: &str = "A public repository needs no token here: run the related call, then read likely files with ghGetFileContent and `matchString`. Searching again with a narrower `path` shortens the list.";

/// The listing is the whole answer of a refused search of paths.
const LISTED_PATHS_HINT: &str =
    "A public repository needs no token here: the related call lists the matching paths.";

/// The ways to the files of a search GitHub refused for want of a token, at
/// the row's ref and path, best first; `None` without a `repo`. A reply
/// offers the first its host can run ([`one_of`]): git serves a public
/// repository anonymously, so the clone comes first (two or three requests
/// however many files it holds), then the listing that writes the files, for
/// a server that reads files but clones none, then the listing alone, for
/// one that reads none. Each reaches every level: the searched text may be
/// at any. A search of paths is answered by its listing.
pub(super) fn without_token(query: &GhSearchCodeQuery) -> Option<Value> {
    query.repo.as_ref()?;
    // The path itself, whatever its name looks like: a file was read before
    // the search, and a listing asked for one offers its read.
    let listing = scope_listing(query, scope_path(query).unwrap_or_default(), true)?;
    let mut row = listing["input"]["queries"][0].clone();
    let mut written = row.clone();
    written["materialize"] = json!(true);
    if row.get("include").is_none() {
        // A listing with a name filter takes every level; a plain one, one.
        row["include"] = json!(["*"]);
    }
    let listed = |row: Value| Continuation::related(ToolId::GhStructure, row).build();
    if !query
        .match_in
        .contains(&GhSearchCodeQueryMatchInItem::Content)
    {
        let paths = one_of(listed(row), ToolId::GhStructure, LISTED_PATHS_HINT);
        return Some(json!({ "viewTree": paths }));
    }
    let mut calls = json!({});
    if let Some(clone) = clone_of(query, requested_ref(query), scope_path(query)) {
        calls["cloneRepo"] = one_of(clone, ToolId::LocalSearch, SEARCH_CLONE_HINT);
    }
    calls["writeTree"] = one_of(listed(written), ToolId::LocalSearch, SEARCH_WRITTEN_HINT);
    calls["viewTree"] = one_of(listed(row), ToolId::GhGetFileContent, READ_LISTED_HINT);
    Some(calls)
}

/// Keywords are ANDed literals, so an item holding a standalone `OR` ran as
/// one phrase. The same search once per alternative, in one call; `None`
/// when no item has one or the alternatives exceed one call's rows.
pub(super) fn or_split(query: &GhSearchCodeQuery) -> Option<Value> {
    let (index, alternatives) = query
        .keywords
        .iter()
        .enumerate()
        .find_map(|(index, item)| {
            let words = item.split_whitespace().collect::<Vec<_>>();
            let alternatives = words
                .split(|word| *word == "OR")
                .filter(|group| !group.is_empty())
                .map(|group| group.join(" "))
                .collect::<Vec<_>>();
            (alternatives.len() > 1).then_some((index, alternatives))
        })?;
    if alternatives.len()
        > octocode_runtime_base::response::result::rows_per_call(ToolId::GhSearchCode)
    {
        return None;
    }
    let rows = alternatives
        .into_iter()
        .map(|alternative| {
            let mut row = fresh_query_row(ToolId::GhSearchCode, &query_row(query, &[]));
            row["keywords"][index] = json!(alternative);
            row
        })
        .collect::<Vec<_>>();
    Some(Continuation::related_input(ToolId::GhSearchCode, json!({ "queries": rows })).build())
}

/// The row with one keyword per narrowing: an exclusion and its `NOT` are one
/// (`NOT osc8`), so dropping it drops both.
pub(super) fn narrowed_row(query: &GhSearchCodeQuery) -> Value {
    let mut row = query_row(query, &[]);
    let (wanted, excluded) = super::query::terms(query);
    if !excluded.is_empty() {
        let excluded: Vec<String> = excluded
            .into_iter()
            .map(super::spelled::excluding)
            .collect();
        row["keywords"] = wanted
            .into_iter()
            .chain(excluded.iter().map(String::as_str))
            .collect();
    }
    row
}

/// Variants an empty search offers at most: each one is another code search
/// against a quota of 10 per minute.
const BROADEN_VARIANTS: usize = 2;

/// An empty search's broader variants ([`broaden`]): one per set filter
/// (`path`, `filename`, `extensions`), then one per dropped keyword. No more
/// are offered than `quota_room`, the code searches the quota still covers.
pub(super) fn broaden_search(query: &GhSearchCodeQuery, quota_room: usize) -> Option<Value> {
    let row = narrowed_row(query);
    let mut lead = broaden(
        ToolId::GhSearchCode,
        &row,
        &Broaden {
            // Code search indexes only the default branch: a `ref` adds
            // nothing to a broader search.
            strip: &["fields", "ref"],
            groups: &[&["path"], &["nameContains"], &["extensions"]],
            split_lone_keyword: false,
            // A phrase of code is usually an exact snippet: kept whole.
            loosen_phrase: false,
        },
        quota_room.min(BROADEN_VARIANTS),
    )?;
    // An exclusion alone asks for every other file there is.
    let (wanted, excluded) = super::query::terms(query);
    if !excluded.is_empty() && super::query::alternatives(query).is_empty() {
        let rows = lead
            .pointer_mut("/input/queries")
            .and_then(Value::as_array_mut)?;
        rows.retain(|row| {
            let asked = row["keywords"].as_array();
            asked.is_some_and(|asked| wanted.iter().any(|term| asked.contains(&json!(term))))
        });
        if rows.is_empty() {
            return None;
        }
    }
    Some(lead)
}

#[cfg(test)]
mod tests;
