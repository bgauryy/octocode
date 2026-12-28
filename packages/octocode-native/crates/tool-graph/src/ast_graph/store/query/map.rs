//! `map`: every file of the snapshot, most central first, with why it
//! ranks and the declarations other files reach.
//!
//! The ranking is PageRank (importer → imported) over the production edges
//! between files: imports, and the calls, uses and inherits of their
//! symbols lifted to their files, each weighted by its sites, at the query's
//! binding floor. Plain PageRank lets an import cycle pass rank around
//! itself, so two files that import only each other outrank a file half the
//! scope depends on; here each import cycle (a strongly connected group of
//! the import edges) is one node of the ranking, and its rank is split among
//! its files by their PageRank over the whole file graph. Cycles that only
//! calls close stay as they are: a call between modules is a dependency,
//! not a loop of one module. Every file is ranked and listed, the ranks sum
//! to 1, and equal ranks list in key order. `target` personalizes the
//! ranking: rank starts at its files, so they and what they use come first,
//! and a file they never reach ranks 0.
use super::*;
use crate::ast_graph::algorithms::{personalized_page_rank, rank_tie_class};
use octocode_contract_types::GraphMapDeclaration;

/// The edge kinds a map ranks by: a file's dependencies on another file.
const MAP_EDGES: [EdgeKind; 4] = [
    EdgeKind::Imports,
    EdgeKind::Calls,
    EdgeKind::Uses,
    EdgeKind::Inherits,
];

/// The file graph a map ranks: files in key order, and each file's
/// production edges to other files with the sites behind them.
struct FileGraph {
    files: Vec<u32>,
    /// `out[i]`: `(j, sites)` from file `i` to file `j`, `j` ascending.
    out: Vec<Vec<(u32, f64)>>,
    /// `imports[i]`: the files file `i` imports, ascending.
    imports: Vec<Vec<u32>>,
    fan_in: Vec<usize>,
    fan_out: Vec<usize>,
}

impl Query<'_> {
    pub(super) fn map(&self) -> Result<GraphOutput, GraphOutput> {
        let g = self.g;
        let filter = EdgeFilter {
            kinds: MAP_EDGES.to_vec(),
            weakest: self.flags.weakest,
            tests: false,
        };
        let graph = file_graph(g, &filter, self.cancel)?;
        let seeds = self.map_seeds(&graph)?;
        let rank = map_rank(&graph, &seeds, &|| self.cancel.check().is_err());
        check(self.cancel)?;
        let n = graph.files.len();
        let mut order = (0..n).collect::<Vec<_>>();
        order.sort_by(|a, b| {
            rank_tie_class(rank[*b], n)
                .cmp(&rank_tie_class(rank[*a], n))
                .then_with(|| g.key(graph.files[*a]).cmp(g.key(graph.files[*b])))
        });
        let window = self.window();
        let mut rows = Vec::new();
        for index in order
            .iter()
            .skip(window.start)
            .take(window.end.saturating_sub(window.start))
        {
            check(self.cancel)?;
            let file = graph.files[*index];
            let mut row = Map::new();
            row.insert("path".into(), json!(g.key(file)));
            row.insert(
                "rank".into(),
                json!(super::super::detect::significant(rank[*index])),
            );
            row.insert("fanIn".into(), json!(graph.fan_in[*index]));
            row.insert("fanOut".into(), json!(graph.fan_out[*index]));
            let declarations = self.key_declarations(file, &filter)?;
            if !declarations.is_empty() {
                row.insert("declarations".into(), Value::Array(declarations));
            }
            rows.push(Value::Object(row));
        }
        let mut extra = Map::new();
        // The one ranking a map has is its description's: never restated.
        if first_page(self.options) {
            extra.extend(edges_extra(&filter, false));
            if !seeds.is_empty() {
                let mut around = seeds
                    .iter()
                    .map(|index| g.key(graph.files[*index]).to_owned())
                    .collect::<Vec<_>>();
                around.sort();
                extra.insert("around".into(), json!(around));
            }
        }
        Ok(run_page(
            self.options,
            g,
            extra,
            Page {
                total: n,
                rows,
                start: window.start,
            },
        ))
    }

    /// The files `target` names, as indexes into `graph.files`: a file, a
    /// symbol's file, or every file under a directory that names no node.
    fn map_seeds(&self, graph: &FileGraph) -> Result<Vec<usize>, GraphOutput> {
        let g = self.g;
        let mut seeds = Vec::new();
        for reference in self.options.sources() {
            let files = match g.directory(reference) {
                Some((_, files)) => files,
                None => {
                    let id = self.resolve(reference, None)?;
                    let file = g.file_of(id);
                    if g.t.nodes[file as usize].kind != NodeKind::File {
                        return Err(GraphOutput::error(
                            ErrorCode::InvalidInput,
                            format!(
                                "`map` ranks around files, symbols or directories; {reference:?} names a package"
                            ),
                        ));
                    }
                    vec![file]
                }
            };
            seeds.extend(files.into_iter().filter_map(|file| {
                graph
                    .files
                    .binary_search_by(|f| g.key(*f).cmp(g.key(file)))
                    .ok()
            }));
        }
        seeds.sort_unstable();
        seeds.dedup();
        Ok(seeds)
    }

    /// A file's key declarations, signatures only: every symbol another file
    /// reaches by an admitted binding (`refs`: how many files), then every
    /// exported top-level declaration nothing references yet; most
    /// referenced first, then in source order.
    fn key_declarations(&self, file: u32, filter: &EdgeFilter) -> Result<Vec<Value>, GraphOutput> {
        let g = self.g;
        let top = contained_symbols(g, file);
        let mut keyed = Vec::new();
        for symbol in descendants(g, file) {
            check(self.cancel)?;
            let mut from =
                g.t.incoming(symbol)
                    .filter(|edge| edge.kind.is_binding() && filter.admits(edge))
                    .map(|edge| g.file_of(edge.src))
                    .filter(|src| *src != file)
                    .collect::<Vec<_>>();
            from.sort_unstable();
            from.dedup();
            let node = g.t.nodes[symbol as usize];
            let exported = node.flags & FLAG_EXPORTED != 0 && top.contains(&symbol);
            if from.is_empty() && !exported {
                continue;
            }
            keyed.push((from.len(), node.line, symbol));
        }
        keyed.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        let file_key = g.key(file);
        let mut out = Vec::new();
        for (refs, line, symbol) in keyed {
            let node = g.t.nodes[symbol as usize];
            let key = g.key(symbol);
            let name = key
                .strip_prefix(file_key)
                .and_then(|rest| rest.strip_prefix('#'))
                .unwrap_or(key);
            let (params, returns) = g.signature(symbol, self.cancel)?;
            // Each source file has a u32 node id, so the distinct count fits i64.
            let refs = i64::try_from(refs).map_err(|_| {
                GraphOutput::error(
                    ErrorCode::ScopeTooBroad,
                    "map reference count exceeds the wire range",
                )
            })?;
            out.push(json!(GraphMapDeclaration {
                symbol_name: name.to_owned(),
                kind: g.t.str(node.detail).to_owned(),
                line: i64::from(line),
                params,
                returns,
                refs: (refs > 0).then_some(refs),
            }));
        }
        Ok(out)
    }
}

/// The production edges `filter` admits between distinct files, lifted from
/// symbols to their files and summed by sites.
fn file_graph(
    g: &Graph,
    filter: &EdgeFilter,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> Result<FileGraph, GraphOutput> {
    let mut files =
        g.t.node_ids()
            .filter(|id| g.t.nodes[*id as usize].kind == NodeKind::File && g.in_scope(*id))
            .collect::<Vec<_>>();
    files.sort_by(|a, b| g.key_order(*a, *b));
    let mut index = vec![usize::MAX; g.t.nodes.len()];
    for (at, file) in files.iter().enumerate() {
        index[*file as usize] = at;
    }
    let sites = g.sites(cancel)?;
    let mut weights = vec![BTreeMap::<u32, f64>::new(); files.len()];
    let mut imports = vec![std::collections::BTreeSet::<u32>::new(); files.len()];
    for id in g.t.node_ids() {
        check(cancel)?;
        for edge in g.t.out(id) {
            if !filter.admits(edge) {
                continue;
            }
            let (from, to) = (
                index[g.file_of(edge.src) as usize],
                index[g.file_of(edge.dst) as usize],
            );
            if from == usize::MAX || to == usize::MAX || from == to {
                continue;
            }
            let behind = sites.behind(edge, false) as f64;
            let to = octocode_engine::num::saturating_u32(to);
            *weights[from].entry(to).or_default() += behind;
            if edge.kind == EdgeKind::Imports {
                imports[from].insert(to);
            }
        }
    }
    let mut fan_in = vec![0; files.len()];
    for targets in &weights {
        for target in targets.keys() {
            fan_in[*target as usize] += 1;
        }
    }
    let fan_out = weights.iter().map(BTreeMap::len).collect();
    let out = weights
        .into_iter()
        .map(|targets| targets.into_iter().collect())
        .collect();
    Ok(FileGraph {
        files,
        out,
        imports: imports
            .into_iter()
            .map(|targets| targets.into_iter().collect())
            .collect(),
        fan_in,
        fan_out,
    })
}

/// Each file's map rank (see the module note): PageRank over the import
/// cycles as nodes, each cycle's rank split by its files' PageRank over the
/// file graph; teleporting evenly, or to `seeds` alone.
fn map_rank(graph: &FileGraph, seeds: &[usize], stopped: &dyn Fn() -> bool) -> Vec<f64> {
    let n = graph.files.len();
    if n == 0 {
        return Vec::new();
    }
    let teleport = if seeds.is_empty() {
        vec![1.0 / n as f64; n]
    } else {
        let mut teleport = vec![0.0; n];
        for seed in seeds {
            teleport[*seed] = 1.0 / seeds.len() as f64;
        }
        teleport
    };
    let all = (0..octocode_engine::num::saturating_u32(n)).collect::<Vec<_>>();
    let files = personalized_page_rank(n, &all, &graph.out, Some(&teleport), stopped);
    let groups =
        octocode_engine::graph::strongly_connected_components(all.iter().copied(), n, |at| {
            graph.imports[at as usize].iter().copied()
        });
    let mut group_of = vec![0_u32; n];
    for (group, members) in groups.iter().enumerate() {
        for member in members {
            group_of[*member as usize] = octocode_engine::num::saturating_u32(group);
        }
    }
    let k = groups.len();
    let mut condensed = vec![BTreeMap::<u32, f64>::new(); k];
    let mut group_teleport = vec![0.0; k];
    for (from, targets) in graph.out.iter().enumerate() {
        let source = group_of[from];
        group_teleport[source as usize] += teleport[from];
        for (to, weight) in targets {
            let target = group_of[*to as usize];
            if target != source {
                *condensed[source as usize].entry(target).or_default() += weight;
            }
        }
    }
    let condensed = condensed
        .into_iter()
        .map(|targets| targets.into_iter().collect())
        .collect::<Vec<Vec<_>>>();
    let groups_all = (0..octocode_engine::num::saturating_u32(k)).collect::<Vec<_>>();
    let group_rank =
        personalized_page_rank(k, &groups_all, &condensed, Some(&group_teleport), stopped);
    let mut rank = vec![0.0; n];
    for (group, members) in groups.iter().enumerate() {
        let within = members.iter().map(|m| files[*m as usize]).sum::<f64>();
        for member in members {
            let share = if within > 0.0 {
                files[*member as usize] / within
            } else {
                1.0 / members.len() as f64
            };
            rank[*member as usize] = group_rank[group] * share;
        }
    }
    rank
}
