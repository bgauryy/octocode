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
        Ok(page_of(
            result,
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
