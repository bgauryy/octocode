//! Bounded, deterministic questions over a published snapshot.
//!
//! Every list operation pages with `limit`/`offset`, states its page as
//! `pagination`, and on a cut carries a typed `next` continuation that the
//! tool adapter makes executable; paging is success, so the exit stays 0.
#[cfg(test)]
use super::format::GraphTables;
use super::format::{Confidence, EdgeKind, EdgeRec, FLAG_EXPORTED, NONE, NodeKind, ProvenanceRec};
use super::{Channel, GRAPH_FILE, GraphOutput, MANIFEST_FILE, Resume, graph_home, list_snapshots};
use crate::ast_graph::types::DiagnosticCode;
use octocode_contract_types::ErrorCode;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::response::exit::ExitClass;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

mod answers;
mod assess;
mod budget;
mod cochange;
mod coverage;
mod evidence;
mod find;
mod flags;
mod health;
mod lean;
mod load;
mod lookup;
mod map;
mod options;
pub(super) mod package_above;
mod paging;
mod place;
mod references;
pub mod saved;
mod shape;
mod shown;
mod sites;
mod snapshots;
mod sources;
mod traverse;
mod walks;
mod window;
use answers::*;
use find::*;
use flags::*;
use health::*;
use load::*;
use lookup::*;
pub use options::QueryOptions;
use paging::*;
pub(crate) use paging::{query_row, typed_row};
pub use saved::SavedRows;
pub use snapshots::SnapshotReads;
pub(in crate::ast_graph::store) use snapshots::Tables;
use walks::*;
use window::*;

/// The page and depth bounds of a graph query are the `graphQuery` tool
/// contract's, so the CLI and MCP surfaces page the same way.
#[expect(
    clippy::panic,
    reason = "a missing default is a contract defect caught by contract tests"
)]
fn default_limit() -> usize {
    octocode_runtime_base::contracts::query_schema_number(
        octocode_runtime_base::id::ToolId::GraphQuery,
        None,
        "limit",
        "default",
    )
    .and_then(|limit| usize::try_from(limit).ok())
    .unwrap_or_else(|| panic!("contract declares no default for graphQuery limit"))
}
/// Change reviews start with three dependency hops; `depth` widens the scope.
const DEFAULT_IMPACT_DEPTH: u32 = 3;
/// `issues` hides findings below this tier unless `minTier` says otherwise.
const DEFAULT_MIN_TIER: u8 = 90;
const MAX_CANDIDATES: usize = 20;
/// Ranked `find` rows an unknown reference suggests.
const MAX_SUGGESTIONS: usize = 5;
const MAX_CYCLE_MEMBERS: usize = 50;

/// Declares every operation once: its name (`OPS`, the CLI's choices) and the
/// variant `run` dispatches on, so a listed operation cannot lack a handler.
macro_rules! operations {
    ($($variant:ident => $name:literal),+ $(,)?) => {
        pub const OPS: &[&str] = &[$($name),+];

        #[derive(Clone, Copy)]
        enum Op {
            $($variant),+
        }

        impl Op {
            fn parse(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

operations! {
    Stats => "stats",
    Find => "find",
    Candidates => "candidates",
    Node => "node",
    Symbols => "symbols",
    Deps => "deps",
    Dependents => "dependents",
    Callers => "callers",
    Callees => "callees",
    Path => "path",
    Walk => "walk",
    Cycles => "cycles",
    Hubs => "hubs",
    Map => "map",
    Cochange => "cochange",
    Diagnostics => "diagnostics",
    Witnesses => "witnesses",
    Unresolved => "unresolved",
    Stale => "stale",
    Issues => "issues",
    Impact => "impact",
    Drift => "drift",
}

#[derive(Default)]
struct Graph {
    compact_provenance: bool,
    /// Characters a page of the answer may take as the response delivers
    /// it: the row's response window ([`Graph::fit_page`]).
    page_budget: Option<usize>,
    explicit_path: Option<PathBuf>,
    /// The requested directory below the snapshot's root, as a slash path
    /// relative to it (a node key's spelling): answers cover only it.
    scope_prefix: Option<String>,
    id: String,
    manifest: std::sync::Arc<Value>,
    t: snapshots::Tables,
    selective: Option<std::cell::RefCell<super::format::SnapshotReader>>,
    /// The reads and integrity checks behind a query: test evidence of how
    /// little it decoded, never in a response.
    #[cfg(test)]
    validation: Option<Value>,
    source_budget:
        std::cell::RefCell<octocode_runtime_base::response::source_evidence::ProjectionBudget>,
    /// Each edge's source occurrences, counted on first use ([`Graph::sites`]).
    sites: std::cell::OnceCell<std::sync::Arc<sites::Sites>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Out,
    In,
    Both,
}

type Failure = Box<GraphOutput>;

fn fail(code: ErrorCode, message: impl Into<String>) -> Failure {
    Box::new(GraphOutput::error(code, message))
}

/// Runs one query against a published snapshot, without a cancellation.
#[cfg(test)]
pub(crate) fn query(options: &QueryOptions, paths: &PathPolicy) -> GraphOutput {
    query_cancellable(
        options,
        paths,
        &octocode_runtime_base::execution::cancel::NeverCancel,
    )
}

pub(super) fn query_cancellable(
    options: &QueryOptions,
    paths: &PathPolicy,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> GraphOutput {
    match run(options, paths, cancel) {
        Ok(output) | Err(output) => output,
    }
}

fn run(
    options: &QueryOptions,
    paths: &PathPolicy,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> Result<GraphOutput, GraphOutput> {
    run_with(options, paths, cancel, Decode::Selective)
}

fn run_with(
    options: &QueryOptions,
    paths: &PathPolicy,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    decode: Decode,
) -> Result<GraphOutput, GraphOutput> {
    cancel
        .check()
        .map_err(|message| GraphOutput::error(ErrorCode::Cancelled, message))?;
    let Some(op) = Op::parse(&options.op) else {
        return Err(GraphOutput::error(
            ErrorCode::InvalidInput,
            format!(
                "unknown op {:?}; expected one of: {}",
                options.op,
                OPS.join(", ")
            ),
        ));
    };
    let flags = Flags::parse(options)?;
    let mut graph = load_with(options, paths, cancel, decode).map_err(|failure| *failure)?;
    graph.compact_provenance = !options.include_provenance;
    graph.page_budget = options.response_window;
    let mut pinned = options.clone();
    if let Some(path) = &graph.explicit_path {
        pinned.graph = Some(path.to_string_lossy().into_owned());
    }
    let options = &pinned;
    cancel
        .check()
        .map_err(|message| GraphOutput::error(ErrorCode::Cancelled, message))?;
    let query = Query {
        options,
        g: &graph,
        flags,
        cancel,
        pending: Default::default(),
    };
    let g = &graph;
    // `stale` is the freshness check itself: its answer states it once. A
    // walk reads one immutable snapshot, so its first page checks the tree
    // and states the verdict for the whole walk; a later page repeats
    // neither the check nor the statement.
    let freshness =
        if options.check_freshness && !continues_walk(options) && !matches!(op, Op::Stale) {
            let root = Path::new(graph.manifest["root"].as_str().unwrap_or_default());
            let is_fresh = super::snapshot_is_fresh_coalesced(
                &graph.id,
                paths,
                root,
                &graph.t,
                &graph.manifest,
                cancel,
            )
            .map_err(|message| GraphOutput::error(ErrorCode::Cancelled, message))?;
            let analysis_current = super::analysis_current(&graph.manifest);
            Some(json!({"fresh": is_fresh && analysis_current,
            "analysisCurrent": analysis_current}))
        } else {
            None
        };
    let result = (|| match op {
        Op::Stats => stats(g, options),
        Op::Candidates => query.candidates(),
        Op::Witnesses | Op::Unresolved => query.evidence(),
        Op::Find => {
            // No text: every node (of the kind), ranked like any match.
            let text = options.target.as_deref().unwrap_or_default();
            Ok(run_page(
                options,
                g,
                Map::new(),
                find(g, text, query.flags.kind, query.window(), cancel)?,
            ))
        }
        Op::Node => node(g, query.target("a node reference")?, cancel),
        Op::Symbols => {
            let roots = query.symbol_roots()?;
            let (extra, page) = symbols(g, &roots, query.window(), cancel)?;
            Ok(run_page(options, g, extra, page))
        }
        Op::Deps | Op::Dependents | Op::Callers | Op::Callees | Op::Walk => query.traversal(),
        Op::Path => query.path(),
        Op::Cycles => {
            let filter = query.filter(&[EdgeKind::Imports]).production();
            let page = cycles(g, &filter, options)?;
            let mut extra = edges_extra(&filter, !query.flags.edge_kinds.is_empty());
            let listing = options.list.as_deref() == Some("cycleNodes");
            if listing {
                extra.insert("list".into(), json!("cycleNodes"));
                extra.insert("cycle".into(), json!(options.target));
            } else {
                // What was assessed, so no cycle is told from not assessed.
                extra.insert("counts".into(), cycle_coverage(g, &filter, page.total));
            }
            let mut out = run_page(options, g, extra, page);
            if !listing && out.class == ExitClass::Empty {
                let counts = &out.value["counts"];
                let hint = format!(
                    "No cycle: assessed {} files and {} edges of the requested kinds.",
                    counts["files"], counts["edges"]
                );
                octocode_runtime_base::response::result::add_hints(&mut out.value, [hint]);
            }
            Ok(out)
        }
        Op::Hubs => query.hubs(),
        Op::Map => query.map(),
        Op::Cochange => query.cochange(),
        Op::Diagnostics => Ok(run_page(
            options,
            g,
            Map::new(),
            diagnostics(g, options.target.as_deref()),
        )),
        Op::Impact => query.impact(),
        Op::Issues => query.issues(paths),
        Op::Drift => query.drift(paths),
        Op::Stale => {
            let (extra, page) = stale(g, paths);
            let mut out = run_page(options, g, extra, page);
            if out.value["fresh"] == true {
                out.class = ExitClass::Success;
            }
            Ok(out)
        }
    })();
    let (mut output, failed) = match result {
        Ok(output) => (output, false),
        Err(output) => (output, true),
    };
    if graph.compact_provenance {
        // A site row is placed by column while its span still names its
        // file's text; the lean view then drops the span.
        graph.place_sites(&mut output.value, paths);
        lean::project(&mut output.value);
    }
    if !failed
        && matches!(
            op,
            Op::Impact | Op::Deps | Op::Dependents | Op::Callers | Op::Path
        )
    {
        query.widen_scope(&mut output.value);
    }
    graph.rebase_paths(&mut output.value);
    if !failed {
        shape::state_once(
            &mut output.value,
            matches!(
                op,
                Op::Find
                    | Op::Symbols
                    | Op::Deps
                    | Op::Dependents
                    | Op::Callers
                    | Op::Callees
                    | Op::Walk
                    | Op::Impact
            ),
        );
    }
    graph.close_sources(&mut output, cancel)?;
    #[cfg(test)]
    if let Some(reader) = &graph.selective {
        output.validation = Box::new(reader.borrow().validation());
    } else if let Some(validation) = &graph.validation {
        output.validation = Box::new(validation.clone());
    }
    if failed {
        return Err(output);
    }
    if options.edges.iter().any(|edge| edge == "passes")
        && first_page(options)
        && output.value.get("argumentCoverage").is_none()
    {
        output.value["argumentCoverage"] = graph.manifest["argumentCoverage"].clone();
    }
    // A fresh, current snapshot is the expected state: only a stale or
    // outdated one is stated.
    if let Some(freshness) = freshness.filter(|state| state["fresh"] != json!(true)) {
        stale_leads(
            &mut output.value,
            output.class == ExitClass::Empty,
            &graph.manifest,
        );
        output.value["freshness"] = freshness;
    }
    graph.fit_page(&mut output, options, cancel)?;
    graph.authorize_source_page(
        &output.value,
        paths,
        matches!(op, Op::Witnesses | Op::Unresolved),
    )?;
    query.retain_pending(&output);
    #[cfg(test)]
    if let Some(reader) = &graph.selective {
        output.validation = Box::new(reader.borrow().validation());
    }
    cancel
        .check()
        .map_err(|message| GraphOutput::error(ErrorCode::Cancelled, message))?;
    Ok(output)
}

/// An answer from a snapshot older than its tree or its analysis: rows may
/// be out of date, and an empty answer may be empty only because the
/// snapshot predates them (a `drift` whose head was never rebuilt). A note
/// says which, and `related` holds the graphBuild that replaces the snapshot,
/// with the walk it was built with.
fn stale_leads(value: &mut Value, empty: bool, manifest: &Value) {
    let note = if empty {
        "This snapshot predates changes to its files or analysis (freshness.fresh: false), so the empty answer may only be stale: run the related graphBuild, then repeat the query on the snapshot it returns."
    } else {
        "This snapshot predates changes to its files or analysis (freshness.fresh: false), so rows may be out of date: graphQuery stale lists what changed, and the related graphBuild replaces the snapshot."
    };
    if empty {
        octocode_runtime_base::response::result::add_hints(value, [note.to_owned()]);
    } else {
        octocode_runtime_base::response::paging::push_warnings(value, [note.to_owned()]);
    }
    if let Some(lead) = health::reingest_call(manifest) {
        // Current rows come only from a snapshot rebuilt on the tree.
        let lead = octocode_runtime_base::response::result::required_call(lead);
        octocode_runtime_base::response::result::attach_related(value, lead);
    }
}

/// `extra.edges`: the edge kinds a page followed, stated only when the
/// request chose them; the operation's default kinds are not echoed.
fn edges_extra(filter: &EdgeFilter, requested: bool) -> Map<String, Value> {
    let mut extra = Map::new();
    if requested {
        extra.insert(
            "edges".into(),
            json!(filter.kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>()),
        );
    }
    if filter.binds() {
        extra.insert("confidence".into(), json!(filter.weakest.as_str()));
    }
    if !filter.tests {
        extra.insert("testEdges".into(), json!("excluded"));
    }
    extra
}

/// One query against one loaded graph.
struct Query<'q> {
    options: &'q QueryOptions,
    g: &'q Graph,
    flags: Flags,
    cancel: &'q dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    /// The full row set this page computed, for [`Query::retain_pending`].
    pending: saved::Pending,
}

#[cfg(test)]
mod evidence_list_tests;
#[cfg(test)]
mod load_tests;
#[cfg(test)]
mod traversal_limits_tests;

#[cfg(test)]
mod window_tests;

#[cfg(test)]
mod selective_evidence_tests;
#[cfg(test)]
mod selective_tests;
#[cfg(test)]
mod selective_topology_tests;
#[cfg(test)]
mod shown_tests;
