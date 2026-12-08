//! Cancellable single-root and multi-root folder + unsaved-buffer search for [`Bridge`].

use std::collections::HashSet;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Mutex;

use anyhow::{Result, bail};
use tiny_agent::window::{CallContext, SearchMatch, SearchQuery, SearchResult};

use super::super::Call;
use super::super::fs_access::read_disk;
use super::super::roots::{ResolvedPath, WorkspaceRoots};
use super::Bridge;

#[cfg(test)]
static LAST_METRICS: Mutex<Option<tiny_search::SearchMetrics>> = Mutex::new(None);
#[cfg(test)]
static BATCHES_SEEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(test)]
pub(in crate::agent) fn last_search_metrics() -> Option<tiny_search::SearchMetrics> {
    *LAST_METRICS.lock().ok()?
}

#[cfg(test)]
pub(in crate::agent) fn search_batches_seen() -> usize {
    BATCHES_SEEN.load(std::sync::atomic::Ordering::Acquire)
}

#[cfg(test)]
pub(in crate::agent) fn clear_last_search_metrics() {
    BATCHES_SEEN.store(0, std::sync::atomic::Ordering::Release);
    if let Ok(mut guard) = LAST_METRICS.lock() {
        *guard = None;
    }
}

impl Bridge {
    fn search_single_file(
        &self,
        resolved: &ResolvedPath,
        engine: &tiny_search::Query,
    ) -> Result<SearchResult> {
        let full_ask = resolved.full.clone();
        let text = match self.ask(|reply| Call::Text {
            full: full_ask,
            reply,
        }) {
            Some(Some((text, _))) => text,
            _ => read_disk(&resolved.full, &resolved.shown)?,
        };
        let (found, unread_beyond) =
            tiny_search::search_text_bounded(Path::new(&resolved.shown), &text, engine)?;
        let matches = found
            .into_iter()
            .map(|m| SearchMatch {
                path: resolved.shown.clone(),
                line: m.line as usize,
                text: m.text,
            })
            .collect();
        Ok(SearchResult {
            matches,
            unread_beyond,
            not_searched: Vec::new(),
        })
    }

    pub(super) fn search_inner(
        &self,
        call: &CallContext,
        query: &SearchQuery,
    ) -> Result<SearchResult> {
        if call.is_cancelled() {
            bail!("search cancelled");
        }
        let roots = self.roots_snapshot();
        let engine = tiny_search::Query {
            text: query.text.clone(),
            match_case: query.match_case,
            whole_word: query.whole_word,
            regex: query.regex,
            exclude_globs: roots.exclude_globs.clone(),
        };

        let targets: Vec<(String, PathBuf)> = match query.path.as_deref() {
            Some(raw) => {
                let resolved = roots.resolve(raw)?;
                if resolved.full.is_file() {
                    return self.search_single_file(&resolved, &engine);
                }
                vec![(resolved.shown, resolved.full)]
            }
            None => roots
                .entries
                .iter()
                .map(|e| {
                    let prefix = if roots.is_multi() {
                        e.name.clone()
                    } else {
                        String::new()
                    };
                    (prefix, e.path.clone())
                })
                .collect(),
        };

        let unsaved: Vec<(PathBuf, String)> = self
            .ask(|reply| Call::Unsaved { reply })
            .unwrap_or_default()
            .into_iter()
            .filter(|(full, _)| targets.iter().any(|(_, dir)| full.starts_with(dir)))
            .collect();
        if call.is_cancelled() {
            bail!("search cancelled");
        }
        let held_full: HashSet<PathBuf> = unsaved.iter().map(|(full, _)| full.clone()).collect();

        let (mut matches, mut unread_beyond) = scan_folders(&targets, &engine, &held_full, call)?;
        unread_beyond |= append_unsaved(&roots, &unsaved, &engine, &mut matches)?;
        matches.sort_by(|a, b| (a.path.as_str(), a.line).cmp(&(b.path.as_str(), b.line)));
        if matches.len() > tiny_search::MAX_MATCHES {
            matches.truncate(tiny_search::MAX_MATCHES);
            unread_beyond = true;
        }
        Ok(SearchResult {
            matches,
            unread_beyond,
            not_searched: Vec::new(),
        })
    }
}

fn scan_folders(
    targets: &[(String, PathBuf)],
    engine: &tiny_search::Query,
    held_full: &HashSet<PathBuf>,
    call: &CallContext,
) -> Result<(Vec<SearchMatch>, bool)> {
    let mut matches = Vec::new();
    let mut unread_beyond = false;
    for (prefix, folder) in targets {
        let (summary, metrics) = tiny_search::search_cancellable(
            folder,
            engine,
            call.cancel.as_atomic(),
            &mut |batch| {
                #[cfg(test)]
                BATCHES_SEEN.fetch_add(1, std::sync::atomic::Ordering::Release);
                for found in batch {
                    let abs = folder.join(&found.path);
                    if !held_full.contains(&abs) {
                        let rel_str = if prefix.is_empty() {
                            found.path.to_string_lossy().into_owned()
                        } else {
                            format!("{prefix}/{}", found.path.to_string_lossy())
                        };
                        matches.push(SearchMatch {
                            path: rel_str,
                            line: found.line as usize,
                            text: found.text,
                        });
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
        unread_beyond |= summary.more;
    }
    Ok((matches, unread_beyond))
}

fn append_unsaved(
    roots: &WorkspaceRoots,
    unsaved: &[(PathBuf, String)],
    engine: &tiny_search::Query,
    matches: &mut Vec<SearchMatch>,
) -> Result<bool> {
    let mut unread_beyond = false;
    for (full, text) in unsaved {
        let Some(rel_str) = roots.relative_shown(full) else {
            continue;
        };
        let (found, more) = tiny_search::search_text_bounded(Path::new(&rel_str), text, engine)?;
        unread_beyond |= more;
        for item in found {
            matches.push(SearchMatch {
                path: rel_str.clone(),
                line: item.line as usize,
                text: item.text,
            });
        }
    }
    Ok(unread_beyond)
}
