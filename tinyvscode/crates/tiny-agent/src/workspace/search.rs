//! Run-once search paging: a connection keeps its last search result and pages from it.
//!
//! A call without `offset` (or with 0) runs the search and keeps the result under its query. A
//! call with an `offset` and the same query pages from the kept result, so following each
//! `nextOffset` returns every match exactly once, even if files change meanwhile. A call with an
//! offset and a different query runs that query first.

use anyhow::Result;
use serde_json::{Value, json};

use crate::window::{CallContext, SearchQuery, SearchResult, Window};

/// Matches per page when the call gives no `limit`.
pub const DEFAULT_PAGE: usize = 100;

/// The kept result of one connection.
#[derive(Debug, Default)]
pub struct Pages {
    kept: Option<(SearchQuery, SearchResult)>,
}

impl Pages {
    /// One page of `query`'s matches, as the tool's result.
    pub fn page(
        &mut self,
        window: &mut impl Window,
        call: &CallContext,
        query: SearchQuery,
        offset: Option<usize>,
        limit: Option<usize>,
    ) -> Result<Value> {
        let offset = offset.unwrap_or(0);
        let reuse = offset > 0 && self.kept.as_ref().is_some_and(|(kept, _)| *kept == query);
        let mode = query.result_mode.clone();
        let (_, result) = match self.kept.take() {
            Some(kept) if reuse => self.kept.insert(kept),
            _ => {
                let result = window.search(call, &query)?;
                if call.is_cancelled() {
                    anyhow::bail!("search cancelled");
                }
                self.kept.insert((query, result))
            }
        };
        Ok(page_mode(
            result,
            &mode,
            offset,
            limit.unwrap_or(DEFAULT_PAGE).max(1),
        ))
    }
}

/// `matches[offset..offset + limit]` with the total, the next offset when more remain, and the
/// unread disclosure.
pub fn page_of(result: &SearchResult, offset: usize, limit: usize) -> Value {
    let total = result.matches.len();
    let start = offset.min(total);
    let end = start.saturating_add(limit).min(total);
    let matches: Vec<Value> = result.matches[start..end]
        .iter()
        .map(|m| json!({ "path": m.path, "line": m.line, "text": m.text }))
        .collect();
    let mut page = json!({ "matches": matches, "total": total, "offset": start, "unreadBeyond": result.unread_beyond });
    if end < total {
        page["nextOffset"] = json!(end);
    }
    if !result.not_searched.is_empty() {
        page["unsavedNotSearched"] = json!(result.not_searched);
    }
    if result.unread_beyond {
        page["unread"] = json!(format!(
            "The search engine stopped after {total} matches; matches past them were not read. Narrow `path` or the query to reach them."
        ));
    }
    page
}

/// File filters share the editor engine's include/exclude convention.
impl SearchQuery {
    pub fn engine_globs(&self, workspace_excludes: &[String]) -> Result<Vec<String>> {
        let mut globs = Vec::new();
        for (includes, patterns) in [(true, &self.include_globs), (false, &self.exclude_globs)] {
            for pattern in patterns {
                anyhow::ensure!(
                    !pattern.starts_with(['+', '!']) && !pattern.trim().is_empty(),
                    "Use includeGlobs/excludeGlobs without + or ! prefixes"
                );
                globs.push(if includes {
                    format!("+{pattern}")
                } else {
                    pattern.clone()
                });
            }
        }
        globs.extend_from_slice(workspace_excludes);
        Ok(globs)
    }
}

pub fn page_mode(result: &SearchResult, mode: &str, offset: usize, limit: usize) -> Value {
    if mode == "matches" {
        return page_of(result, offset, limit);
    }
    let mut files = std::collections::BTreeMap::<&str, usize>::new();
    for hit in &result.matches {
        *files.entry(&hit.path).or_default() += 1;
    }
    let total = files.len();
    let end = offset.saturating_add(limit).min(total);
    let rows: Vec<_> = files
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|(path, count)| {
            if mode == "count" {
                json!({"path":path,"count":count})
            } else {
                json!(path)
            }
        })
        .collect();
    let mut value = json!({"files":rows,"total":total,"matchCount":result.matches.len(),"complete":!result.unread_beyond,"unreadBeyond":result.unread_beyond});
    if end < total {
        value["nextOffset"] = json!(end);
    }
    if result.unread_beyond {
        value["unread"] = json!(
            "Engine match limit reached; file list and counts are partial. Narrow path/globs/query."
        );
    }
    if !result.not_searched.is_empty() {
        value["unsavedNotSearched"] = json!(result.not_searched);
    }
    value
}

#[cfg(test)]
mod modes_tests {
    use super::*;
    #[test]
    fn file_counts_page_without_claiming_unread_matches_are_complete() {
        let result = SearchResult {
            matches: vec![
                crate::window::SearchMatch {
                    path: "a.rs".into(),
                    line: 1,
                    text: "x".into(),
                },
                crate::window::SearchMatch {
                    path: "a.rs".into(),
                    line: 2,
                    text: "x".into(),
                },
                crate::window::SearchMatch {
                    path: "b.rs".into(),
                    line: 1,
                    text: "x".into(),
                },
            ],
            unread_beyond: true,
            not_searched: vec!["dirty.rs".into()],
        };
        let first = page_mode(&result, "count", 0, 1);
        assert_eq!(first["files"], json!([{"path":"a.rs","count":2}]));
        assert_eq!(first["complete"], false);
        assert_eq!(first["unsavedNotSearched"], json!(["dirty.rs"]));
        let next = page_mode(
            &result,
            "files",
            usize::try_from(first["nextOffset"].as_u64().unwrap()).unwrap(),
            1,
        );
        assert_eq!(next["files"], json!(["b.rs"]));
        assert!(next.get("nextOffset").is_none());
    }
}
