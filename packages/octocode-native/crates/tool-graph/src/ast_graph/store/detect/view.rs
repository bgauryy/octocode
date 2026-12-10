//! The precomputed file-level view every detector reads.
use super::*;
use crate::ast_graph::algorithms::rank_tie_class;

/// Precomputed file-level views shared by every detector.
pub(super) struct View<'a> {
    pub(super) t: &'a GraphTables,
    /// File node ids in key order.
    pub(super) files: Vec<u32>,
    /// Node → owning file node.
    pub(super) file_of: Vec<u32>,
    /// Runtime import adjacency between authored files, production edges
    /// only (sorted, distinct). Edges within one Rust module tree are left
    /// out ([`rust_lineage`]): they draw the tree, not a dependency.
    pub(super) out: Vec<Vec<u32>>,
    pub(super) inc: Vec<Vec<u32>>,
    /// First importing line per runtime edge.
    pub(super) edge_line: BTreeMap<(u32, u32), u32>,
    /// File → (component dir, name, meta `ecosystem[;library][;templates]`).
    pub(super) component: BTreeMap<u32, (&'a str, &'a str, &'a str)>,
    /// Entrypoints by rule: the inferred ones, or the caller's (`explicit`).
    pub(super) entries: BTreeMap<u32, &'a str>,
    pub(super) rank: Vec<f64>,
    pub(super) rank_percentile: Vec<f64>,
}

impl<'a> View<'a> {
    /// The view of `t`; `entries` (file keys) replace the inferred
    /// entrypoints.
    pub(super) fn new(
        t: &'a GraphTables,
        entries: Option<&[String]>,
        stopped: &(dyn Fn() -> bool + Sync),
    ) -> Self {
        let n = t.nodes.len();
        let files = t
            .node_ids()
            .filter(|id| t.nodes[*id as usize].kind == NodeKind::File)
            .collect::<Vec<_>>();
        let file_of = t.nodes.iter().map(|node| node.file).collect::<Vec<_>>();
        let mut out = vec![Vec::new(); n];
        let mut inc = vec![Vec::new(); n];
        let mut edge_line = BTreeMap::new();
        for edge in &t.edges {
            // Test code is no production dependency.
            if edge.kind != EdgeKind::Imports || edge.src == edge.dst || edge.test {
                continue;
            }
            let (src, dst) = (&t.nodes[edge.src as usize], &t.nodes[edge.dst as usize]);
            if src.kind != NodeKind::File || dst.kind != NodeKind::File {
                continue;
            }
            if (src.flags | dst.flags) & (ROLE_NOT_AUTHORED | ROLE_DECLARATION) != 0 {
                continue;
            }
            // Neither is support code (examples, benchmarks, stories).
            if src.flags & ROLE_SUPPORT != 0 {
                continue;
            }
            // Type-only and deferred (dynamic, on-call) imports are no
            // evidence of a structural violation.
            if matches!(load(t.str(edge.detail)), Load::TypeOnly | Load::Deferred) {
                continue;
            }
            // A Rust module and the modules below it are one module tree:
            // `use super::x` and `use child::y` between them are no
            // structural coupling (hubs, cycles, placement).
            if rust_lineage(t, edge.src, edge.dst) {
                continue;
            }
            out[edge.src as usize].push(edge.dst);
            inc[edge.dst as usize].push(edge.src);
            let line = edge_line.entry((edge.src, edge.dst)).or_insert(edge.line);
            *line = (*line).min(edge.line);
        }
        for list in out.iter_mut().chain(inc.iter_mut()) {
            list.sort_unstable();
            list.dedup();
        }
        let component = t
            .components
            .iter()
            .map(|(node, dir, name, meta)| (*node, (t.str(*dir), t.str(*name), t.str(*meta))))
            .collect();
        let entries = match entries {
            Some(keys) => keys
                .iter()
                .filter_map(|key| t.by_key(key))
                .map(|node| (node, "explicit"))
                .collect(),
            None => t
                .entries
                .iter()
                .map(|(node, rule)| (*node, t.str(*rule)))
                .collect(),
        };
        let mut view = Self {
            t,
            files,
            file_of,
            out,
            inc,
            edge_line,
            component,
            entries,
            rank: Vec::new(),
            rank_percentile: Vec::new(),
        };
        // A stopped run's report is not kept ([`super::detect`]).
        view.rank = view.page_rank(stopped);
        view.rank_percentile = view.percentiles(&view.rank);
        view
    }

    pub(super) fn key(&self, id: u32) -> &'a str {
        self.t.str(self.t.nodes[id as usize].key)
    }
    pub(super) fn is_entry(&self, file: u32) -> bool {
        self.entries.contains_key(&file)
    }
    pub(super) fn flags(&self, file: u32) -> Roles {
        self.t.nodes[file as usize].flags
    }
    pub(super) fn language(&self, file: u32) -> &'a str {
        self.t.str(self.t.nodes[file as usize].detail)
    }
    pub(super) fn authored(&self, file: u32) -> bool {
        // Unparsed (oversized) files have no facts to judge.
        self.flags(file) & (ROLE_NOT_AUTHORED | ROLE_DECLARATION | ROLE_UNPARSED) == 0
    }
    /// A file that may be a subject of a production-code finding.
    /// Go/JVM/.NET files share a package scope without importing each
    /// other, so file-level structure (reachability, hubs, file cycles) is
    /// not observable for them; package-level detectors still apply.
    pub(super) fn package_scoped(&self, file: u32) -> bool {
        PACKAGE_SCOPED.contains(&self.language(file))
    }
    /// A production file whose file-level structure the graph observes.
    pub(super) fn file_level(&self, file: u32) -> bool {
        self.production(file) && !self.package_scoped(file)
    }
    pub(super) fn meta(&self, file: u32) -> &'a str {
        self.component.get(&file).map_or("", |(_, _, meta)| *meta)
    }
    pub(super) fn production(&self, file: u32) -> bool {
        self.authored(file) && self.flags(file) & ROLE_NOT_PRODUCTION == 0
    }
    pub(super) fn impact(&self, file: u32) -> f64 {
        self.rank_percentile
            .get(file as usize)
            .copied()
            .unwrap_or(0.5)
    }
    pub(super) fn line(&self, src: u32, dst: u32) -> Option<u32> {
        self.edge_line
            .get(&(src, dst))
            .copied()
            .filter(|l| *l != NONE)
    }

    /// PageRank over runtime imports (importer → imported), every edge
    /// alike: a file many important files depend on ranks high
    /// ([`crate::ast_graph::algorithms::page_rank`]).
    pub(super) fn page_rank(&self, stopped: &dyn Fn() -> bool) -> Vec<f64> {
        let out = self
            .out
            .iter()
            .map(|targets| targets.iter().map(|target| (*target, 1.0)).collect())
            .collect::<Vec<_>>();
        crate::ast_graph::algorithms::page_rank(self.t.nodes.len(), &self.files, &out, stopped)
    }

    /// Each file's position among the files ordered by `values`, in
    /// `[0, 1]`. Equal values share one percentile (the mean of their
    /// positions): structurally equal files must score alike, so ties are
    /// never broken by node id. Ties are [`rank_tie_class`]es: PageRank sums
    /// in edge order, so symmetric files can differ in the last bits.
    pub(super) fn percentiles(&self, values: &[f64]) -> Vec<f64> {
        let tie_key = |file: u32| rank_tie_class(values[file as usize], self.files.len());
        let mut order = self.files.clone();
        order.sort_by_key(|file| (tie_key(*file), *file));
        let mut out = vec![0.5; self.t.nodes.len()];
        let denominator = (order.len().max(2) - 1) as f64;
        let mut start = 0;
        while start < order.len() {
            let key = tie_key(order[start]);
            let end = start
                + order[start..]
                    .iter()
                    .take_while(|f| tie_key(**f) == key)
                    .count();
            let shared = (start + end - 1) as f64 / 2.0 / denominator;
            for file in &order[start..end] {
                out[*file as usize] = shared;
            }
            start = end;
        }
        out
    }

    /// Files transitively depending on `file` through runtime imports
    /// (modules of one Rust module tree excluded, as everywhere in the view),
    /// and the import distance of the farthest one.
    pub(super) fn dependents(&self, file: u32) -> (usize, u32) {
        let mut seen = BTreeSet::from([file]);
        let mut queue = VecDeque::from([(file, 0_u32)]);
        let mut farthest = 0;
        while let Some((id, level)) = queue.pop_front() {
            farthest = farthest.max(level);
            for next in &self.inc[id as usize] {
                if seen.insert(*next) {
                    queue.push_back((*next, level + 1));
                }
            }
        }
        (seen.len() - 1, farthest)
    }

    /// Node-level forward reachability over every edge kind from `seeds`;
    /// reaching a symbol also reaches (loads) its file. Test edges are
    /// followed only with `tests`: production code is not kept alive by
    /// the test code beside it.
    pub(super) fn reach(&self, seeds: &[u32], tests: bool) -> Vec<bool> {
        self.origins(seeds, tests)
            .into_iter()
            .map(|origin| origin != NONE)
            .collect()
    }

    /// [`Self::reach`] that keeps, per node, the seed whose breadth-first
    /// walk reached it first (`NONE`: unreached).
    pub(super) fn origins(&self, seeds: &[u32], tests: bool) -> Vec<u32> {
        let mut origin = vec![NONE; self.t.nodes.len()];
        let mut queue = VecDeque::new();
        for seed in seeds {
            if origin[*seed as usize] == NONE {
                origin[*seed as usize] = *seed;
                queue.push_back(*seed);
            }
        }
        while let Some(id) = queue.pop_front() {
            let from = origin[id as usize];
            let file = self.file_of[id as usize];
            let mut visit = |next: u32, queue: &mut VecDeque<u32>| {
                if next != NONE && origin[next as usize] == NONE {
                    origin[next as usize] = from;
                    queue.push_back(next);
                }
            };
            visit(file, &mut queue);
            for edge in self.t.out(id).iter().filter(|edge| tests || !edge.test) {
                visit(edge.dst, &mut queue);
            }
        }
        origin
    }
}

/// Whether `a` and `b` are Rust files of one module tree: one is a module
/// declared below the other (`tree.rs` or `tree/mod.rs` and `tree/child.rs`;
/// a crate root and any module of its crate). Their `use` edges are the
/// module tree, not coupling: no hub, cycle or placement evidence.
pub(super) fn rust_lineage(t: &GraphTables, a: u32, b: u32) -> bool {
    let (na, nb) = (&t.nodes[a as usize], &t.nodes[b as usize]);
    if t.str(na.detail) != "rust" || t.str(nb.detail) != "rust" {
        return false;
    }
    let below = |parent: &str, child: &str| {
        let dir = rust_module_child_dir(parent);
        dir == "."
            || child
                .strip_prefix(dir.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    };
    let (ka, kb) = (t.str(na.key), t.str(nb.key));
    below(ka, kb) || below(kb, ka)
}
