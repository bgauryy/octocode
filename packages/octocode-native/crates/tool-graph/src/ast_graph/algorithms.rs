//! The graph algorithms every surface shares: the one cycle engine (`graph
//! query cycles`, the `cycle` detector and `drift` read [`Cycles`] over a
//! syntactic file graph) and the one PageRank ([`page_rank`]: the `issues`
//! impact percentile and `hubs` `rankBy:"pageRank"`).

use super::edges::Load;
use super::file_table::FileId;
use octocode_engine::graph::strongly_connected_components;
use octocode_engine::num::saturating_u32;

/// Bit-packed set of [`Load`] classifications present on one `(src, dst)` file edge.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct LoadMask(u8);

impl LoadMask {
    #[inline]
    pub(crate) const fn of(load: Load) -> Self {
        let bit = match load {
            Load::Eager => 1 << 0,
            Load::Deferred => 1 << 1,
            Load::TypeOnly => 1 << 2,
            Load::CompileTime => 1 << 3,
            Load::ModuleTree => 1 << 4,
            Load::Unknown => 1 << 5,
            Load::Data => 1 << 6,
        };
        Self(bit)
    }

    #[inline]
    pub(crate) fn union(&mut self, other: Self) {
        self.0 |= other.0;
    }

    #[inline]
    pub(crate) const fn has(self, load: Load) -> bool {
        (self.0 & Self::of(load).0) != 0
    }

    #[inline]
    pub(crate) const fn without_non_dependency(self) -> Self {
        Self(self.0 & !(Self::of(Load::Data).0 | Self::of(Load::ModuleTree).0))
    }

    #[inline]
    pub(crate) const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Dense `FileId`-indexed file graph over borrowed `GraphTables` strings.
pub(crate) struct IndexedFileGraph<'t> {
    /// Sorted `(key, GraphTables node_id)` entries indexed by `FileId`.
    pub files: Box<[(&'t str, u32)]>,
    /// `GraphTables` node id -> `FileId.0`, or `u32::MAX` when unkept.
    pub table_to_fid: Vec<u32>,
    /// Sorted, deduplicated outgoing `(dst, loads)` adjacency per `FileId`.
    pub edges: Vec<Vec<(FileId, LoadMask)>>,
}

impl<'t> IndexedFileGraph<'t> {
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.files.len()
    }

    #[inline]
    pub(crate) fn key(&self, id: FileId) -> &'t str {
        self.files[id.index()].0
    }

    #[inline]
    pub(crate) fn node_id(&self, id: FileId) -> u32 {
        self.files[id.index()].1
    }
}

/// The code graph without its module tree: no data or `rust-module` edges,
/// and no edge from a module file to one of its ancestors in that tree.
fn dependency_graph(graph: &IndexedFileGraph<'_>) -> Vec<Vec<(FileId, LoadMask)>> {
    let n = graph.len();
    let mut parent: Vec<Option<FileId>> = vec![None; n];
    for (src_idx, row) in graph.edges.iter().enumerate() {
        let src = FileId(saturating_u32(src_idx));
        for &(target, mask) in row {
            if mask.has(Load::ModuleTree) && parent[target.index()].is_none() {
                parent[target.index()] = Some(src);
            }
        }
    }
    let is_ancestor = |file: FileId, target: FileId| {
        let mut current = file;
        for _ in 0..n {
            let Some(up) = parent[current.index()] else {
                return false;
            };
            if up == target {
                return true;
            }
            current = up;
        }
        false
    };
    graph
        .edges
        .iter()
        .enumerate()
        .map(|(src_idx, row)| {
            let file = FileId(saturating_u32(src_idx));
            row.iter()
                .copied()
                .filter(|&(target, _)| !is_ancestor(file, target))
                .filter_map(|(target, mask)| {
                    let dep = mask.without_non_dependency();
                    (!dep.is_empty()).then_some((target, dep))
                })
                .collect()
        })
        .collect()
}

fn scc_ids(
    uses: &[Vec<(FileId, LoadMask)>],
    real_only: bool,
    keep: impl Fn(LoadMask) -> bool,
) -> Vec<Vec<FileId>> {
    let n = uses.len();
    let raw = strongly_connected_components(0..saturating_u32(n), n, |id| {
        uses[id as usize]
            .iter()
            .filter(|&&(_, mask)| keep(mask))
            .map(|&(dst, _)| dst.0)
    });
    let mut out: Vec<Vec<FileId>> = raw
        .into_iter()
        .map(|comp| {
            let mut ids: Vec<FileId> = comp.into_iter().map(FileId).collect();
            ids.sort_unstable();
            ids
        })
        .collect();
    out.sort_unstable_by_key(|comp| comp[0]);
    if real_only {
        out.retain(|comp| {
            comp.len() > 1
                || uses[comp[0].index()]
                    .binary_search_by_key(&comp[0], |&(dst, _)| dst)
                    .ok()
                    .is_some_and(|pos| keep(uses[comp[0].index()][pos].1))
        });
    }
    out
}

/// Condensation of the `FileId` dependency graph.
pub(super) struct CondensedIds {
    pub components: Vec<Vec<FileId>>,
    pub edges: Vec<Vec<usize>>,
}

fn condense_ids(uses: &[Vec<(FileId, LoadMask)>]) -> CondensedIds {
    let components = scc_ids(uses, false, |_| true);
    let mut component_of = vec![0_usize; uses.len()];
    for (comp_idx, members) in components.iter().enumerate() {
        for &fid in members {
            component_of[fid.index()] = comp_idx;
        }
    }
    let mut edges = vec![Vec::new(); components.len()];
    for (src_idx, row) in uses.iter().enumerate() {
        let from_comp = component_of[src_idx];
        for &(dst, _) in row {
            let to_comp = component_of[dst.index()];
            if from_comp != to_comp {
                edges[from_comp].push(to_comp);
            }
        }
    }
    for row in &mut edges {
        row.sort_unstable();
        row.dedup();
    }
    CondensedIds { components, edges }
}

/// What a cycle group's import edges establish about module load.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CycleLoad {
    /// Eager edges alone close a loop inside the group.
    Runtime,
    /// A loop closes only with an edge of unknown load: neither proven.
    Unknown,
    /// No loop runs at module load.
    NoLoad,
}

impl CycleLoad {
    /// The `runtime` value of a cycle row.
    pub(super) fn as_json(self) -> serde_json::Value {
        match self {
            Self::Runtime => serde_json::Value::Bool(true),
            Self::Unknown => serde_json::Value::String("unknown".to_owned()),
            Self::NoLoad => serde_json::Value::Bool(false),
        }
    }
}

/// The cycles of a file graph as every cycle surface reports them: the
/// strongly connected groups of the dependency graph (module trees left
/// out), and inside each the groups its runtime edges close.
pub(super) struct Cycles {
    /// The dependency graph: the file graph without its module trees.
    pub uses: Vec<Vec<(FileId, LoadMask)>>,
    /// Its condensation; a cycle group is a component of several files or
    /// one importing itself.
    pub condensed: CondensedIds,
    /// The cycle groups of the runtime subgraph of `uses`.
    runtime_groups: std::sync::OnceLock<Vec<Vec<FileId>>>,
    /// The cycle groups with edges of unknown load counted as eager.
    possible_groups: std::sync::OnceLock<Vec<Vec<FileId>>>,
}

impl Cycles {
    pub(super) fn of(graph: &IndexedFileGraph<'_>) -> Self {
        let uses = dependency_graph(graph);
        let condensed = condense_ids(&uses);
        Self {
            uses,
            condensed,
            runtime_groups: std::sync::OnceLock::new(),
            possible_groups: std::sync::OnceLock::new(),
        }
    }

    /// Each cycle group with its component id, in condensation order.
    pub(super) fn groups(&self) -> impl Iterator<Item = (usize, &[FileId])> {
        self.condensed
            .components
            .iter()
            .enumerate()
            .filter_map(|(idx, files)| {
                let is_cycle = files.len() > 1
                    || self.uses[files[0].index()]
                        .binary_search_by_key(&files[0], |&(dst, _)| dst)
                        .is_ok();
                is_cycle.then_some((idx, files.as_slice()))
            })
    }

    /// What the edges inside sorted `members` (one static group) establish.
    pub(super) fn load_within(&self, members: &[FileId]) -> CycleLoad {
        let within = |groups: &[Vec<FileId>]| {
            groups
                .iter()
                .any(|group| group.iter().all(|file| members.binary_search(file).is_ok()))
        };
        if within(
            self.runtime_groups
                .get_or_init(|| scc_ids(&self.uses, true, |mask| mask.has(Load::Eager))),
        ) {
            return CycleLoad::Runtime;
        }
        if within(self.possible_groups.get_or_init(|| {
            scc_ids(&self.uses, true, |mask| {
                mask.has(Load::Eager) || mask.has(Load::Unknown)
            })
        })) {
            return CycleLoad::Unknown;
        }
        CycleLoad::NoLoad
    }
}

/// Damping of [`page_rank`]: the share of rank that follows edges.
const DAMPING: f64 = 0.85;
/// [`page_rank`] stops once an iteration moves the ranks less than this in
/// total (L1).
const CONVERGED: f64 = 1e-6;
/// [`page_rank`] iterations at most.
const ITERATIONS: usize = 50;
/// Relative PageRank resolution: values closer than this fraction of the
/// mean rank are one tie. [`page_rank`] stops at an L1 change below
/// [`CONVERGED`], so finer differences are summation order, not structure.
pub(super) const RANK_TIE: f64 = 1e-9;

/// Weighted PageRank over `members`, node ids into a table of `len` nodes.
/// `out[node]` lists `(target, weight)` edges, targets among `members`: a
/// member passes its damped rank to its targets in proportion to their
/// weights; one without positive out-weight (dangling) spreads it evenly over
/// every member, as the undamped share is. Members' ranks sum to 1; any other
/// node ranks 0. Unit weights give the classic, unweighted PageRank.
/// `stopped` is polled every [`crate::ast_graph::limits::POLL_STEPS`] edges;
/// once it answers true the ranks of the last whole iteration return, and
/// the caller, which asked, discards them.
pub(super) fn page_rank(
    len: usize,
    members: &[u32],
    out: &[Vec<(u32, f64)>],
    stopped: &dyn Fn() -> bool,
) -> Vec<f64> {
    personalized_page_rank(len, members, out, None, stopped)
}

/// [`page_rank`] whose undamped share and dangling rank return to the
/// members in proportion to `teleport` (by node id; non-negative, summing to
/// 1 over `members`) instead of evenly: rank starts at the teleport's members
/// and flows along the edges from them, so a member neither they nor its
/// predecessors reach ranks 0. `None` is the even teleport of [`page_rank`].
pub(super) fn personalized_page_rank(
    len: usize,
    members: &[u32],
    out: &[Vec<(u32, f64)>],
    teleport: Option<&[f64]>,
    stopped: &dyn Fn() -> bool,
) -> Vec<f64> {
    let count = members.len().max(1) as f64;
    let mut rank = vec![0.0; len];
    for node in members {
        rank[*node as usize] = teleport.map_or(1.0 / count, |t| t[*node as usize]);
    }
    let edges = |node: u32| out.get(node as usize).map_or(&[][..], Vec::as_slice);
    // Each member's out-weight, summed once in edge order: the sum every
    // iteration took, so the ranks are the same to the bit.
    let totals = members
        .iter()
        .map(|node| edges(*node).iter().map(|(_, weight)| *weight).sum::<f64>())
        .collect::<Vec<_>>();
    let poll = crate::ast_graph::limits::POLL_STEPS as usize;
    let mut steps = 0_usize;
    // Two buffers, swapped: an iteration allocates nothing.
    let mut next = vec![0.0; len];
    for _ in 0..ITERATIONS {
        next.fill(0.0);
        let mut dangling = 0.0;
        for (node, total) in members.iter().zip(&totals) {
            let targets = edges(*node);
            // A member without edges is a step too.
            steps += targets.len().max(1);
            if steps >= poll {
                steps = 0;
                if stopped() {
                    return rank;
                }
            }
            let (r, total) = (rank[*node as usize], *total);
            if total > 0.0 {
                let share = r / total;
                for (target, weight) in targets {
                    next[*target as usize] += share * weight;
                }
            } else {
                dangling += r;
            }
        }
        let even = (1.0 - DAMPING) / count + DAMPING * dangling / count;
        let returned = (1.0 - DAMPING) + DAMPING * dangling;
        let mut delta = 0.0;
        for node in members {
            let base = teleport.map_or(even, |t| returned * t[*node as usize]);
            let value = base + DAMPING * next[*node as usize];
            delta += (value - rank[*node as usize]).abs();
            next[*node as usize] = value;
        }
        std::mem::swap(&mut rank, &mut next);
        if delta < CONVERGED {
            break;
        }
    }
    rank
}

/// The tie class of PageRank `value` among `members` nodes: values equal
/// within [`RANK_TIE`] relative to the mean rank share one class, and a
/// higher class is a higher rank.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a rank is at most 1, so the class is at most members / RANK_TIE, far inside i64"
)]
pub(super) fn rank_tie_class(value: f64, members: usize) -> i64 {
    let mean = 1.0 / members.max(1) as f64;
    (value / mean / RANK_TIE).round() as i64
}

#[cfg(test)]
mod page_rank_tests;
#[cfg(test)]
mod tests;
