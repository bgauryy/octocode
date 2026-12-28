//! Call- and type-hierarchy walks (`callers`, `callees`,
//! `supertypes`, `subtypes`).
//!
//! The walk is breadth-first, one level at a time. Nodes are keyed by
//! `(canonical path, selectionRange start/end)` — never by name or by the
//! whole serialized item, whose opaque `data`/`detail` vary. Every edge
//! carries its `level` and, below level 1, the parent (`via`) it connects
//! to; repeated `(parent, node)` pairs merge into one edge with the union of
//! their call sites. A node reached again (cycle or diamond) keeps its edge
//! but is not expanded twice. The request sets the depth; total nodes and
//! per-node fan-out page the walk, each overflow resumable; each level's
//! requests run concurrently under a small bound; per-node failures are
//! collected as data.

use super::failure::LspFailure;
use octocode_lsp::client::NativeLspClient;
use serde_json::Value;

mod bfs;
mod call_only;
mod caller_names;
mod compact;
mod importer_recovery;
mod nodes;
mod outcome;
mod own_calls;
mod public;
mod reference_uses;
mod request;

pub(super) use bfs::Walk;
pub(super) use compact::call_items_payload;
pub(super) use importer_recovery::ImporterRecovery;
pub(super) use nodes::NodeKeys;
pub(super) use outcome::{mark_partial_expansion, mark_truncation};
pub(super) use public::public_edge;
pub(super) use request::{HierarchyRequest, hierarchy, scope_callers};
#[cfg(test)]
pub(super) use {
    bfs::walk_hierarchy,
    caller_names::{FileFacts, name_callers, parsed_outlines, split_module_callers},
    compact::{compact_calls, state_call_end_lines},
    nodes::{builtin_name, is_builtin_lib_declaration},
    outcome::expansion_outcome,
    request::class_uses_warning,
};

/// Baseline hierarchy page bounds at the default response character window.
pub(super) const MAX_HIERARCHY_NODES: usize = 200;
/// Baseline per-node fan-out below the anchor at the default response window.
pub(super) const MAX_HIERARCHY_FAN_OUT: usize = 50;

/// Page bounds of one hierarchy walk, scaled proportionally to the caller's
/// response character window (`charLimit` / `response_window`) rather than
/// fixed literals. Every overflow remains resumable via executable
/// continuations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HierarchyBounds {
    pub(super) max_nodes: usize,
    pub(super) max_fan_out: usize,
}

impl Default for HierarchyBounds {
    fn default() -> Self {
        Self {
            max_nodes: MAX_HIERARCHY_NODES,
            max_fan_out: MAX_HIERARCHY_FAN_OUT,
        }
    }
}

impl HierarchyBounds {
    #[must_use]
    pub(super) fn for_window(char_budget: usize) -> Self {
        let default_window =
            octocode_runtime_base::response::page_windows::page_budget(None).max(1);
        let max_nodes =
            (char_budget.saturating_mul(MAX_HIERARCHY_NODES) / default_window).clamp(50, 2_000);
        let max_fan_out =
            (char_budget.saturating_mul(MAX_HIERARCHY_FAN_OUT) / default_window).clamp(25, 500);
        Self {
            max_nodes,
            max_fan_out,
        }
    }
}

/// One hierarchy expansion request kind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Expansion {
    IncomingCalls,
    OutgoingCalls,
    Supertypes,
    Subtypes,
}

impl Expansion {
    /// The hierarchy node a result leads to, expanded at the next level.
    fn node_of(self, result: &Value) -> Option<&Value> {
        match self {
            Self::IncomingCalls => result.get("from"),
            Self::OutgoingCalls => result.get("to"),
            Self::Supertypes | Self::Subtypes => Some(result),
        }
    }

    pub(super) fn is_call(self) -> bool {
        matches!(self, Self::IncomingCalls | Self::OutgoingCalls)
    }
}

/// The language-server requests a hierarchy walk issues; a seam so the walk
/// is testable over a fake graph. A failure keeps its typed kind, so the
/// row retries only what asking again can change.
pub(super) trait HierarchySource {
    /// Concurrent expansion requests permitted per BFS level.
    fn concurrency(&self) -> usize {
        bfs::LEVEL_CONCURRENCY
    }

    async fn expand(&self, expansion: Expansion, item: Value) -> Result<Value, LspFailure>;
}

impl HierarchySource for NativeLspClient {
    fn concurrency(&self) -> usize {
        if octocode_lsp::config::serves_requests_concurrently(self.config()) {
            bfs::LEVEL_CONCURRENCY
        } else {
            1
        }
    }

    async fn expand(&self, expansion: Expansion, item: Value) -> Result<Value, LspFailure> {
        // The walk keeps each item it is given as a node: the answer is
        // copied only when the response's recorded answers share it.
        match expansion {
            Expansion::IncomingCalls => self.incoming_calls(item).await,
            Expansion::OutgoingCalls => self.outgoing_calls(item).await,
            Expansion::Supertypes => self.type_hierarchy_supertypes(item).await,
            Expansion::Subtypes => self.type_hierarchy_subtypes(item).await,
        }
        .map(std::sync::Arc::unwrap_or_clone)
        .map_err(LspFailure::from)
    }
}

/// One discovered edge. `node` is the raw hierarchy item the edge leads to,
/// `parent` the raw item it was expanded from (`None` only for a
/// reference-derived caller), and `sites` the raw call-site ranges
/// (`fromRanges`).
#[derive(Debug)]
pub(super) struct HierarchyEdge {
    pub(super) node: Value,
    pub(super) parent: Option<Value>,
    pub(super) level: u32,
    pub(super) sites: Vec<Value>,
}

/// Where a node-capped walk can resume: re-anchor on `node` and walk the
/// remaining `depth` levels.
#[derive(Debug)]
pub(super) struct Resume {
    pub(super) node: Value,
    pub(super) depth: u32,
}

#[derive(Debug, Default)]
pub(super) struct HierarchyWalk {
    pub(super) bounds: HierarchyBounds,
    pub(super) edges: Vec<HierarchyEdge>,
    pub(super) failures: Vec<LspFailure>,
    /// Edges to new nodes dropped by [`MAX_HIERARCHY_NODES`].
    pub(super) dropped_edges: usize,
    /// Every parent whose new children the node cap dropped, in walk order
    /// (each once); each gets an executable continuation.
    pub(super) resumes: Vec<Resume>,
    /// Names of nodes whose results were cut to [`MAX_HIERARCHY_FAN_OUT`];
    /// each is also a resume point.
    pub(super) fan_out_capped: Vec<String>,
    /// Names of types below the anchor whose implementation candidates
    /// past the first [`MAX_HIERARCHY_NODES`] were not checked here; each is
    /// also a resume point.
    pub(super) candidate_capped: Vec<String>,
    /// Anchor results listed past the node cap without being expanded; each
    /// is also a resume point.
    pub(super) unexpanded_nodes: usize,
    /// Nodes first reached at the walk's last level: listed, never expanded,
    /// so whether anything lies deeper is unknown. A last-level edge to a
    /// node the walk already expanded is not among them.
    pub(super) unexpanded_last_level: Vec<Value>,
    /// Results naming a file outside the read policy (skipped).
    pub(super) out_of_policy: usize,
    /// Of those, the items and bases named, whose declaration lies outside
    /// the read policy, by name once each (`Send`, `Sync`).
    pub(super) withheld_names: Vec<String>,
    /// Of those, the file URIs the items name, once each: a citation whose
    /// removal while the page ran is a change
    /// ([`super::scope::Scope::cite_withheld`]).
    pub(super) withheld_files: std::collections::BTreeSet<String>,
    /// Results declared in a TypeScript built-in lib file (`lib.*.d.ts`,
    /// e.g. `String.toUpperCase`), kept out of the call graph and listed by
    /// name once each.
    pub(super) builtin_lib: Vec<String>,
    /// Implementation candidates of a subtype walk that name no declaration
    /// (object literals of the type): values, not subtypes.
    pub(super) value_candidates: usize,
}
