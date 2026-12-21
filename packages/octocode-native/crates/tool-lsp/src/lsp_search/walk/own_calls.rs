//! The incoming calls a walk expands on, less those of another method. A
//! server can answer a method with the calls of its whole override family
//! ([`crate::lsp_search::through`]): each expansion keeps the call sites
//! that reach the method it expands, so a sibling's callers are neither
//! listed nor walked.

use super::{Expansion, HierarchySource};
use crate::lsp_search::failure::LspFailure;
use crate::lsp_search::render::into_items;
use crate::lsp_search::source::SourceCache;
use crate::lsp_search::through::{
    Dispatch, Overridden, Place, Site, Targets, answers_for_family, raw_site,
};
use octocode_lsp::client::{NativeLspClient, SnippetReadPolicy};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::policy::path::PathPolicy;
use serde_json::{Value, json};
use std::sync::{Mutex, PoisonError};

/// What the first level's calls target, and what it left out.
#[derive(Default)]
pub(super) struct Judged {
    /// The targets of the anchor's call sites; `None` when the anchor is no
    /// method another declaration can stand for.
    pub(super) targets: Option<Targets>,
    /// The sites left out of the anchor's callers.
    pub(super) left_out: Vec<Site>,
    /// Of those, the calls of a method the anchor overrides.
    pub(super) overridden: Vec<Overridden>,
}

/// A [`HierarchySource`] over `client` whose incoming calls are the
/// expanded method's own.
pub(super) struct OwnCalls<'a> {
    client: &'a NativeLspClient,
    snippet_policy: &'a SnippetReadPolicy,
    cancel: &'a dyn CancellationCheck,
    paths: &'a PathPolicy,
    /// The anchor's declarations: level 1 calls them, whichever item it
    /// was expanded from (a trait member's, an importer's).
    anchors: Vec<Site>,
    judged: Mutex<Judged>,
    below: std::sync::atomic::AtomicBool,
}

impl<'a> OwnCalls<'a> {
    pub(super) fn new(
        client: &'a NativeLspClient,
        snippet_policy: &'a SnippetReadPolicy,
        cancel: &'a dyn CancellationCheck,
        paths: &'a PathPolicy,
        roots: &[Value],
    ) -> Self {
        Self {
            client,
            snippet_policy,
            cancel,
            paths,
            anchors: roots.iter().filter_map(declared).collect(),
            judged: Mutex::default(),
            below: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Level 1 is complete: from here on each expansion answers for the
    /// item it expands.
    pub(super) fn descend(&self) {
        self.below.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// The call sites the first level has left out so far.
    pub(super) fn left_out(&self) -> Vec<Site> {
        self.judged
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .left_out
            .clone()
    }

    /// What the first level's calls target.
    pub(super) fn into_judged(self) -> Judged {
        self.judged
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `calls` (`{from, fromRanges}` results of expanding `parent`) with
    /// the sites that use another method left out, and the callers with no
    /// site left. Only cancellation fails.
    pub(super) async fn own(
        &self,
        parent: &Value,
        mut calls: Vec<Value>,
    ) -> Result<Vec<Value>, LspFailure> {
        let first = !self.below.load(std::sync::atomic::Ordering::Relaxed);
        let anchors = if first {
            self.anchors.clone()
        } else {
            // Below level 1 no site is marked: only a server that answers
            // for the family has any to leave out.
            declared(parent)
                .filter(|site| answers_for_family(&site.path))
                .into_iter()
                .collect()
        };
        let places = anchors
            .iter()
            .map(|site| Place {
                path: site.path.clone(),
                line: site.line,
            })
            .collect();
        let mut sources = SourceCache::new(self.paths);
        let parts = (self.client, self.snippet_policy, self.cancel);
        let Some(dispatch) = Dispatch::for_anchor(parts, &mut sources, places).await? else {
            return Ok(calls);
        };
        let site_of = |call: &Value, range: &Value| raw_site(call["from"]["uri"].as_str()?, range);
        let sites = calls
            .iter()
            .flat_map(|call| {
                call["fromRanges"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(move |range| site_of(call, range))
            })
            .collect::<Vec<_>>();
        let targets = dispatch.resolve(&mut sources, &sites).await;
        self.cancel.check().map_err(LspFailure::cancelled)?;
        let another = sites
            .into_iter()
            .filter_map(|site| {
                let place = targets.another(&site)?.clone();
                Some((site, place))
            })
            .collect::<Vec<_>>();
        if !another.is_empty() {
            calls.retain_mut(|call| {
                let Some(ranges) = call["fromRanges"].as_array() else {
                    return true;
                };
                let kept = ranges
                    .iter()
                    .filter(|range| {
                        site_of(call, range).is_none_or(|site| targets.another(&site).is_none())
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                let calls_it = !kept.is_empty() || ranges.is_empty();
                call["fromRanges"] = json!(kept);
                calls_it
            });
        }
        let mut overridden = Vec::new();
        for anchor in &anchors {
            overridden.extend(Overridden::among(parts, &mut sources, anchor, &another).await?);
        }
        let mut judged = self.judged.lock().unwrap_or_else(PoisonError::into_inner);
        judged.overridden.extend(overridden);
        if first {
            judged.targets.get_or_insert_default().extend(targets);
            judged
                .left_out
                .extend(another.into_iter().map(|(site, _)| site));
        }
        Ok(calls)
    }
}

/// The site of a hierarchy item's name.
fn declared(item: &Value) -> Option<Site> {
    raw_site(item["uri"].as_str()?, item.get("selectionRange")?)
}

impl HierarchySource for OwnCalls<'_> {
    async fn expand(&self, expansion: Expansion, item: Value) -> Result<Value, LspFailure> {
        if expansion != Expansion::IncomingCalls {
            return self.client.expand(expansion, item).await;
        }
        let calls = self.client.expand(expansion, item.clone()).await?;
        Ok(Value::Array(self.own(&item, into_items(calls)).await?))
    }
}
