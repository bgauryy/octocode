use super::leads::{hits_read, unlisted_read};
use super::{GhSearchCodeQuery, GhSearchCodeQueryMatchInItem, Withholds};
use octocode_contract_types::GhGetFileContentQuery;
use octocode_github::{CodeSearchItem, ProviderError};
use octocode_runtime_base::security::scan::ContentScan;
use serde_json::{Value, json};
use std::collections::HashMap;

mod empty_scope;
mod hit_commits;
mod index_ref;
mod line_plan;

pub(super) use empty_scope::{
    empty_hints, empty_scope, owner_exists, path_mode_given_code, qualifier_keyword_hints,
    unsearched_ref,
};
pub(super) use hit_commits::{
    index_commits, line_commit, plan_lines, requested_ref, row_repo, verify_at_ref,
};
pub(super) use index_ref::{disclose_index_ref, index_head};
pub(super) use line_plan::{LinePlan, Resolution};

/// The page's required reads of unresolved source, and what its lines show.
pub(super) struct PageReads {
    /// The reads of the hit lines rows leave unlisted or unresolved, in row
    /// order: the page offers them in `readHits` calls
    /// ([`super::page_facts::add_reads`]).
    pub(super) hits: Vec<GhGetFileContentQuery>,
    /// Secret-shaped values the page's lines show as placeholders.
    pub(super) redacted: usize,
    /// Rows the path policy withholds ([`withheld_row`]): path only.
    pub(super) withheld: usize,
    /// Rows whose blob is over [`super::lines::MAX_SCAN_BYTES`]: not scanned.
    pub(super) oversized: usize,
    /// Rows whose scan panicked: a defect to report, not a missing blob.
    pub(super) panicked: usize,
    /// Required reads without an immutable index commit to verify against.
    pub(super) unanchored: usize,
    /// Path-only candidates whose lookup could not confirm ref membership.
    pub(super) unverified_at_ref: usize,
    /// Of `hits`, the reads of the rest of a long line whose every hit the
    /// row lists in windows: they hold back no hit line.
    pub(super) rest_of_lines: usize,
}

impl PageReads {
    /// Whether a read holds hit lines the page does not list: the page is
    /// then partial for them (`hitLinesNotListed`).
    pub(super) fn holds_back_hits(&self) -> bool {
        self.hits.len() > self.rest_of_lines
    }
}

/// Whether source lines must be read before projecting the returned fields.
/// Content classification needs the normal hit evidence even when the host
/// requests only paths. Ordinary path projections still avoid line reads.
fn reads_lines(query: &GhSearchCodeQuery) -> bool {
    query
        .match_in
        .contains(&GhSearchCodeQueryMatchInItem::Content)
        && (query.fields.is_empty() || picks(query, "matches") || picks(query, "matchedLines"))
}

/// Whether this row's file stays unread, its lines and fragments unshown:
/// the path policy withholds it under the current settings (`withholds`).
/// The path is known before the read that would fetch or cache a copy.
fn withheld_row(withholds: Withholds<'_>, row: &Value) -> bool {
    row.get("path")
        .and_then(Value::as_str)
        .is_some_and(withholds)
}

/// A `fields` pick names `field`.
fn picks(query: &GhSearchCodeQuery, field: &str) -> bool {
    query
        .fields
        .iter()
        .any(|picked| picked.to_string() == field)
}

/// A resolved listing as the row's `matches`: each listed line a numbered
/// row (`"<line>:<text>"`, `"<line>-<text>"` for a context line), as the
/// scan holds it.
fn numbered_matches(lines: &[String]) -> Vec<Value> {
    lines.iter().cloned().map(Value::String).collect()
}

/// What a row's listed hits state about the reads around them, as its
/// `declarations`: each block declaration a hit line declares and each
/// Markdown section holding a hit, once, by line. They are objects the
/// output gate judges field by field, which the response stage then states
/// as line-first outline strings
/// (`"<line>:<kind> <symbolName> (end N)"`), the form localSearch lists
/// its declarations in. One that starts on a line the row lists (`lines`,
/// numbered and ascending) states only what that line does not: its kind,
/// start and end (`"<line>:<kind> (end N)"`), since its name is on that
/// line. Declarations that share a start line keep their names: which of the
/// line's names each declares is not on the line.
pub(super) fn declared_rows(declared: &[super::lines::Declared], lines: &[String]) -> Vec<Value> {
    distinct_declarations(declared)
        .into_iter()
        .map(|(own, shared)| declaration_row(own, shared || !lists_line(lines, own.line)))
        .collect()
}

/// A row's declarations ([`declared_rows`]) once each, by line, and whether
/// another starts on the same line.
pub(super) fn distinct_declarations(
    declared: &[super::lines::Declared],
) -> Vec<(&super::lines::Declared, bool)> {
    let key =
        |own: &super::lines::Declared| (own.line, own.end_line, own.kind.clone(), own.name.clone());
    let mut distinct = declared.iter().collect::<Vec<_>>();
    distinct.sort_unstable_by_key(|own| key(own));
    distinct.dedup_by_key(|own| key(own));
    (0..distinct.len())
        .map(|at| {
            let line = distinct[at].line;
            let shared = (at > 0 && distinct[at - 1].line == line)
                || distinct.get(at + 1).is_some_and(|next| next.line == line);
            (distinct[at], shared)
        })
        .collect()
}

/// One declaration as its row states it: with its name, or (`named` false)
/// by its kind, start and end alone.
pub(super) fn declaration_row(declared: &super::lines::Declared, named: bool) -> Value {
    json!({
        "symbolName": if named { declared.name.as_str() } else { "" },
        "kind": declared.kind,
        "line": declared.line,
        "endLine": declared.end_line,
    })
}

/// Whether `lines` (numbered rows, ascending) list source
/// line `line`.
pub(super) fn lists_line(lines: &[String], line: u32) -> bool {
    lines
        .binary_search_by_key(&line, |entry| super::cut::number(entry))
        .is_ok()
}

pub(super) fn shape_files(
    items: &mut [Value],
    query: &GhSearchCodeQuery,
    withholds: Withholds<'_>,
    resolution: Option<Resolution>,
) -> PageReads {
    let mut hit_reads = Vec::new();
    let mut rest_of_lines = 0;
    // The row each read is of, in the same order.
    let mut read_rows = Vec::new();
    let mut redacted = 0;
    // A withheld row lists its path only, whether or not lines were resolved:
    // no lines, no index fragment, no read lead.
    let mut withheld = 0;
    let mut oversized = 0;
    let mut panicked = 0;
    let mut unanchored = 0;
    let mut unverified_at_ref = 0;
    let reads_lines = reads_lines(query);
    // Each row's path is judged once; shaping never changes a path.
    let unread = items
        .iter()
        .map(|row| withheld_row(withholds, row))
        .collect::<Vec<_>>();
    for (at, (row, &unread)) in items.iter_mut().zip(&unread).enumerate() {
        let Some(row) = row.as_object_mut() else {
            continue;
        };
        if unread {
            withheld += 1;
            row.insert("lineResolved".into(), json!(false));
        } else if resolution.is_none() && reads_lines {
            row.insert("lineResolved".into(), json!(false));
            if let Some(read) = hits_read(query, row, "") {
                hit_reads.push(read);
                read_rows.push(at);
                unanchored += 1;
            }
        }
    }
    if let Some(resolution) = &resolution {
        let rows = items.iter_mut().zip(&resolution.hits).zip(&unread);
        for (at, ((row, (sha, hits)), &unread)) in rows.enumerate() {
            let Some(row) = row.as_object_mut() else {
                continue;
            };
            if unread {
                row.insert("lineResolved".into(), json!(false));
                continue;
            }
            if !sha.is_empty() {
                row.insert("commitSha".into(), json!(sha));
            }
            match hits {
                super::lines::FileHits::Lines {
                    lines,
                    matched,
                    declared,
                    redacted: shown_redacted,
                    subsets,
                    ..
                } if reads_lines => {
                    let windowed = &subsets.windowed;
                    redacted += shown_redacted;
                    // Before the hits that need them: a split row then
                    // delivers a declaration on its hit's part or an earlier
                    // one. They qualify listed lines, so a pick without
                    // `matches` lists none.
                    if !declared.is_empty() && (query.fields.is_empty() || picks(query, "matches"))
                    {
                        row.insert(
                            "declarations".into(),
                            Value::Array(declared_rows(declared, lines)),
                        );
                    }
                    row.insert("matches".into(), Value::Array(numbered_matches(lines)));
                    let unlisted = resolution.unlisted.get(at).cloned().flatten();
                    // Every hit's line number is stated once, with no call
                    // (stored sessions followed 0 of 314 reads): a listed
                    // hit by its `N:` mark (`N-` is its context), each hit a
                    // cut row leaves to its read in `matchedLines`, which so
                    // holds only the hits no listed row carries. A
                    // `matchedLines` pick without `matches` lists none, so
                    // it states them all. Their count is the rows' and these.
                    let lists_rows = query.fields.is_empty() || picks(query, "matches");
                    let shown = |hit: &u32| lists_rows && matched.binary_search(hit).is_ok();
                    let unshown = match &unlisted {
                        Some(unlisted) => Some(
                            unlisted
                                .hits()
                                .iter()
                                .copied()
                                .filter(|hit| !shown(hit))
                                .collect::<Vec<_>>(),
                        ),
                        None if picks(query, "matchedLines") => Some(
                            matched
                                .iter()
                                .copied()
                                .filter(|hit| !shown(hit))
                                .collect::<Vec<_>>(),
                        ),
                        None => None,
                    };
                    if let Some(unshown) = unshown.filter(|hits| !hits.is_empty()) {
                        row.insert("matchedLines".into(), json!(unshown));
                    }
                    if let Some(read) = unlisted
                        .as_ref()
                        .and_then(|unlisted| unlisted_read(query, row, sha, unlisted))
                    {
                        hit_reads.push(read);
                        read_rows.push(at);
                    }
                    // A long line it lists windows of is read on from its
                    // first window, in the byte pages ghGetFileContent serves
                    // it in; that read holds back no hit line.
                    for read in super::leads::lines_read(query, row, sha, windowed) {
                        hit_reads.push(read);
                        read_rows.push(at);
                        rest_of_lines += 1;
                    }
                }
                // A link to a withheld file: its path only, no read lead.
                super::lines::FileHits::Withheld => {
                    withheld += 1;
                    row.insert("lineResolved".into(), json!(false));
                }
                // The path is not at the ref.
                super::lines::FileHits::Missing if resolution.reference.is_some() => {
                    row.insert("atRef".into(), json!(false));
                }
                // The file is at the ref, and no line of it holds a keyword.
                super::lines::FileHits::Unmatched
                    if resolution.reference.is_some() && reads_lines =>
                {
                    row.insert("matchCount".into(), json!(0));
                }
                super::lines::FileHits::Unavailable | super::lines::FileHits::Panicked
                    if !reads_lines =>
                {
                    unverified_at_ref += 1;
                    row.insert("lineResolved".into(), json!(false));
                }
                super::lines::FileHits::Unavailable
                | super::lines::FileHits::Oversized
                | super::lines::FileHits::Panicked => {
                    oversized += usize::from(matches!(hits, super::lines::FileHits::Oversized));
                    panicked += usize::from(matches!(hits, super::lines::FileHits::Panicked));
                    // Not read here (over the scan limit, binary, a failed
                    // read): lead to the keyword lines at the commit, on the
                    // default branch as at a ref. Without a commit, the
                    // read stays reachable and its mutable identity is disclosed.
                    row.insert("lineResolved".into(), json!(false));
                    if let Some(read) = hits_read(query, row, sha) {
                        hit_reads.push(read);
                        read_rows.push(at);
                        unanchored += usize::from(sha.is_empty());
                    }
                }
                _ if reads_lines => {
                    row.insert("lineResolved".into(), json!(false));
                }
                _ => {}
            }
        }
    }
    name_read_calls(items, &read_rows);
    PageReads {
        hits: hit_reads,
        redacted,
        withheld,
        oversized,
        panicked,
        unanchored,
        unverified_at_ref,
        rest_of_lines,
    }
}

/// On a page whose reads ride several `readHits` calls, each row with a
/// read names the call that holds it (`readHits`, that call's `next` key),
/// so one file's read is found without counting rows; one call holds every
/// read of a page that has only it. `read_rows` is each read's row, in the
/// order [`super::page_facts::add_reads`] fills the calls.
fn name_read_calls(items: &mut [Value], read_rows: &[usize]) {
    let per_call = super::page_facts::reads_per_call();
    if read_rows.len() <= per_call {
        return;
    }
    for (position, &at) in read_rows.iter().enumerate() {
        if let Some(row) = items.get_mut(at).and_then(Value::as_object_mut) {
            row.insert(
                "readHits".into(),
                json!(octocode_runtime_base::id::numbered(
                    "readHits",
                    position / per_call
                )),
            );
        }
    }
}

/// Rows whose listed evidence (everything but `path`) is identical, such as
/// the same README in several packages, are listed once: the first keeps the
/// evidence and names every other path in `alsoAt`, in page order. Identical
/// evidence needs identical `matches`, so a row's evidence is rendered only
/// once an earlier row lists the same `matches`, and a kept row's as it was
/// first listed, before any `alsoAt`.
pub(super) fn merge_identical(items: &mut Vec<Value>) {
    // The rows that may take others' paths: each one's index in `kept`, and
    // its evidence once rendered.
    let mut takers: Vec<(usize, Option<String>)> = Vec::new();
    let mut kept: Vec<Value> = Vec::with_capacity(items.len());
    for item in items.drain(..) {
        let listed = item
            .as_object()
            .is_some_and(|row| row.contains_key("matches") && row.contains_key("path"));
        if !listed {
            kept.push(item);
            continue;
        }
        let mut own = None;
        let mut taker = None;
        for (index, theirs) in &mut takers {
            if kept[*index].get("matches") != item.get("matches") {
                continue;
            }
            let theirs = theirs.get_or_insert_with(|| evidence(&kept[*index]).unwrap_or_default());
            let own = own.get_or_insert_with(|| evidence(&item));
            if own.as_deref() == Some(theirs.as_str()) {
                taker = Some(*index);
                break;
            }
        }
        match taker {
            Some(index) => {
                let row: &mut Value = &mut kept[index];
                let path = item["path"].clone();
                match row.get_mut("alsoAt").and_then(Value::as_array_mut) {
                    Some(paths) => paths.push(path),
                    None => {
                        if let Value::Object(fields) = row {
                            let mut rest = std::mem::take(fields);
                            let own = rest.shift_remove("path");
                            fields.extend(own.map(|own| ("path".to_owned(), own)));
                            fields.insert("alsoAt".into(), json!([path]));
                            fields.extend(rest);
                        }
                    }
                }
            }
            None => {
                // A row whose evidence does not render takes no other.
                if own.as_ref().is_none_or(Option::is_some) {
                    takers.push((kept.len(), own.flatten()));
                }
                kept.push(item);
            }
        }
    }
    *items = kept;
}

/// A listed row's evidence, rendered ([`Evidence`]).
fn evidence(row: &Value) -> Option<String> {
    row.as_object()
        .and_then(|row| serde_json::to_string(&Evidence(row)).ok())
}

/// A row's listed evidence: its fields but `path`, rendered exactly as the
/// row would be without that entry, so no copy of the row is made.
struct Evidence<'a>(&'a serde_json::Map<String, Value>);

impl serde::Serialize for Evidence<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().filter(|(key, _)| *key != "path"))
    }
}

pub(super) fn files(
    items: &[CodeSearchItem],
    query: &GhSearchCodeQuery,
    security: &impl ContentScan,
) -> Result<Vec<Value>, ProviderError> {
    let GhSearchCodeQuery {
        match_in, keywords, ..
    } = query;
    let path_only = !match_in.contains(&GhSearchCodeQueryMatchInItem::Content);
    let terms = super::ranking::terms(
        &keywords
            .iter()
            .map(ToString::to_string)
            .chain(
                super::query::alternatives(query)
                    .into_iter()
                    .map(str::to_owned),
            )
            .collect::<Vec<_>>(),
    )?;
    let mut groups: Vec<super::ranking::Group> = Vec::new();
    let mut group_indices = HashMap::new();
    for item in items {
        let group_index = *group_indices
            .entry(item.repository.full_name.clone())
            .or_insert_with(|| {
                groups.push(super::ranking::Group {
                    id: item.repository.full_name.clone(),
                    matches: Vec::new(),
                });
                groups.len() - 1
            });
        let mut scores = Vec::new();
        if !path_only {
            for fragment in &item.text_matches {
                scores.extend(super::fragments::score(
                    fragment, &item.path, &terms, security,
                )?);
            }
        }
        if scores.is_empty() {
            scores.push(super::ranking::score(&item.path, "", &terms));
        }
        for score in scores {
            groups[group_index].matches.push(super::ranking::Match {
                path: item.path.clone(),
                score,
            });
        }
    }
    super::ranking::sort(&mut groups);
    let mut files: Vec<Value> = Vec::new();
    let mut listed = std::collections::HashSet::new();
    for group in groups {
        let (owner, repo) = group.id.split_once('/').unwrap_or(("", &group.id));
        for matched in group.matches {
            // One row per file, at its best-scoring match's rank.
            let key = (group.id.clone(), matched.path.clone());
            if listed.insert(key) {
                files.push(json!({"owner":owner,"repo":repo,"path":matched.path}));
            }
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests;
