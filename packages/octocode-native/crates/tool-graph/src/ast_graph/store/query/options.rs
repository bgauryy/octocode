//! The options of one graph query: a graphQuery row, decoded.
use std::path::PathBuf;

#[derive(Clone, Debug, Default)]
pub struct QueryOptions {
    pub snapshots: Option<std::sync::Arc<super::SnapshotReads>>,
    pub op: String,
    /// The graphQuery `path` that selected the snapshot: every
    /// continuation and hint repeats it with the snapshot id.
    pub path: Option<String>,
    /// The directory the call's `path` names (absolute). Below the snapshot's
    /// root, it scopes the answer to that subtree of the covering snapshot.
    pub scope: Option<PathBuf>,
    /// Full origin objects and `derivation` on every row; lean rows (the
    /// default) mark proven identity origins `"identity"` and omit
    /// `derivation`.
    pub include_provenance: bool,
    pub check_freshness: bool,
    /// Node reference: key, absolute path, name, or `Class.method`.
    pub target: Option<String>,
    /// `witnesses`/`unresolved`: source references beside `target`; rows
    /// come from any of them.
    pub targets: Vec<String>,
    /// `unresolved`: keep only rows with these reasons, before paging.
    pub reasons: Vec<String>,
    /// `witnesses`/`unresolved`: keep only rows of this target name, before
    /// paging.
    pub symbol_name: Option<String>,
    /// Characters this answer may fill: the row's share of the response
    /// page. A list page ends at `limit` rows or this budget, whichever
    /// comes first. `None`: `limit` alone.
    pub response_window: Option<usize>,
    /// Second reference for `path`.
    pub to: Option<String>,
    /// Snapshot directory, `graph.bin` path, id, scope, or a substring of
    /// exactly one id.
    pub graph: Option<String>,
    pub workspace: Option<PathBuf>,
    /// `local.graphHome`: the snapshot home in place of the workspace's.
    pub home: Option<PathBuf>,
    /// Edge kinds to follow (`contains`, `imports`, `uses`, `calls`, `inherits`).
    pub edges: Vec<String>,
    /// Node kind filter (`file`, `symbol`, `package`).
    pub kind: Option<String>,
    /// `out`, `in`, or `both`.
    pub direction: Option<String>,
    /// `hubs`: `degree` (the default) or `pageRank`.
    pub rank_by: Option<String>,
    pub depth: Option<u32>,
    /// Weakest call-edge confidence to follow (`high`, `medium`, `low`).
    pub confidence: Option<String>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    /// The call count of a walk: 1 for its first call, each continuation's
    /// one more. Cursor state only; a page states its `pagination.offset`.
    pub page: Option<usize>,
    /// Internal cycle-member listing selector, copied from an emitted continuation.
    pub list: Option<String>,
    /// `dependents`/`callers`: `files` groups the edges per file.
    pub view: Option<String>,
    /// `issues`: detectors to run (default all).
    pub detectors: Vec<String>,
    /// `issues`: snapshot to diff findings against (new / existing / resolved).
    pub baseline: Option<String>,
    /// `issues`: drop findings scoring below this.
    pub min_score: Option<f64>,
    /// `impact`: additional changed references (files or symbols).
    pub changed: Vec<String>,
    /// `impact`: git revision; files changed since it (plus untracked) seed
    /// the blast radius.
    pub since: Option<String>,
    /// `issues`: lowest finding tier to show (100/90/60; default 90).
    pub min_tier: Option<u8>,
    /// `issues`: entrypoints (node references) in place of the inferred ones.
    pub entries: Vec<String>,
    /// The runtime's retained row sets: a continuation page of a full-row
    /// answer slices the set its first page kept. `None`: every page computes.
    pub rows: Option<std::sync::Arc<super::SavedRows>>,
}

impl QueryOptions {
    /// `target` then `targets`: the source references an evidence page keeps.
    pub(crate) fn sources(&self) -> impl Iterator<Item = &str> {
        self.target.iter().chain(&self.targets).map(String::as_str)
    }
}
