//! Cancellable folder and in-memory search for [`Bridge`].

use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Mutex;

use anyhow::{Result, bail};
use tiny_agent::window::{CallContext, SearchMatch, SearchQuery, SearchResult};

use super::super::Call;
use super::super::fs_access::read_disk;
use super::{Bridge, shown};

#[cfg(test)]
static LAST_METRICS: Mutex<Option<tiny_search::SearchMetrics>> = Mutex::new(None);

#[cfg(test)]
pub(in crate::agent) fn last_search_metrics() -> Option<tiny_search::SearchMetrics> {
    LAST_METRICS.lock().ok().and_then(|g| *g)
}

impl Bridge {
    pub(super) fn search_inner(
        &self,
        call: &CallContext,
        query: &SearchQuery,
    ) -> Result<SearchResult> {
        if call.is_cancelled() {
            bail!("search cancelled");
        }
        let (base, folder) = match query.path.as_deref() {
            Some(path) => self.resolve(path)?,
            None => (PathBuf::new(), self.root.clone()),
        };
        let engine = tiny_search::Query {
            text: query.text.clone(),
            match_case: query.match_case,
            whole_word: query.whole_word,
            regex: query.regex,
            exclude_globs: tiny_config::DEFAULT_EXCLUDE_GLOBS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        };
        if folder.is_file() {
            let text = match self.ask(|reply| Call::Text {
                relative: base.clone(),
                reply,
            }) {
                Some(Some((text, _))) => text,
                _ => read_disk(&folder, &shown(&base))?,
            };
            let found = tiny_search::search_text(&base, &text, &engine)?;
            let unread_beyond = found.len() > tiny_search::MAX_MATCHES;
            let matches = found
                .into_iter()
                .take(tiny_search::MAX_MATCHES)
                .map(|m| SearchMatch {
                    path: shown(&m.path),
                    line: m.line as usize,
                    text: m.text,
                })
                .collect();
            return Ok(SearchResult {
                matches,
                unread_beyond,
                not_searched: Vec::new(),
            });
        }
        let unsaved: Vec<(PathBuf, String)> = self
            .ask(|reply| Call::Unsaved { reply })
            .unwrap_or_default()
            .into_iter()
            .filter(|(path, _)| path.starts_with(&base))
            .collect();
        if call.is_cancelled() {
            bail!("search cancelled");
        }
        let held = |relative: &Path| unsaved.iter().any(|(path, _)| path == relative);
        let to_match = |found: tiny_search::Match, relative: &Path| SearchMatch {
            path: shown(relative),
            line: found.line as usize,
            text: found.text,
        };
        let mut matches = Vec::new();
        let (summary, metrics) = tiny_search::search_cancellable(
            &folder,
            &engine,
            call.cancel.as_atomic(),
            &mut |batch| {
                for found in batch {
                    let relative = base.join(&found.path);
                    if !held(&relative) {
                        matches.push(to_match(found, &relative));
                    }
                }
            },
        )?;
        #[cfg(test)]
        if let Ok(mut guard) = LAST_METRICS.lock() {
            *guard = Some(metrics);
        }
        #[cfg(not(test))]
        let _ = metrics;
        if summary.cancelled || call.is_cancelled() {
            bail!("search cancelled");
        }
        for (relative, text) in &unsaved {
            for found in tiny_search::search_text(relative, text, &engine)? {
                matches.push(to_match(found, relative));
            }
        }
        matches.sort_by(|a, b| (a.path.as_str(), a.line).cmp(&(b.path.as_str(), b.line)));
        Ok(SearchResult {
            matches,
            unread_beyond: summary.more,
            not_searched: Vec::new(),
        })
    }
}
