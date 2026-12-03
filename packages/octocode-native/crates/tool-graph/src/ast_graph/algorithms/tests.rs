use super::{CycleLoad, Cycles, IndexedFileGraph, LoadMask};
use crate::ast_graph::edges::{Load, load};
use crate::ast_graph::file_table::FileId;
use octocode_engine::graph::{FileGraphNode, condense, scc_filtered};
use std::collections::BTreeMap;

#[test]
fn indexed_cycles_match_string_condensation_and_load_classification() {
    let files = [
        ("a.ts", 0_u32),
        ("b.ts", 1),
        ("c.ts", 2),
        ("lib.rs", 3),
        ("sub.rs", 4),
    ];
    let raw_edges: &[(&str, &str, &str)] = &[
        ("a.ts", "b.ts", "static-import"),
        ("b.ts", "a.ts", "type-use-import"),
        ("b.ts", "c.ts", "dynamic-import"),
        ("c.ts", "a.ts", "dynamic-import"),
        ("lib.rs", "sub.rs", "rust-module"),
        ("sub.rs", "lib.rs", "static-import"),
    ];

    let mut string_uses = BTreeMap::<String, FileGraphNode>::new();
    for &(name, _) in &files {
        string_uses.insert(name.to_owned(), FileGraphNode::default());
    }
    for &(src, dst, kind) in raw_edges {
        if (src, dst) == ("sub.rs", "lib.rs") || matches!(load(kind), Load::ModuleTree | Load::Data)
        {
            continue;
        }
        string_uses
            .get_mut(src)
            .expect("src")
            .edges
            .entry(dst.to_owned())
            .or_default()
            .insert(kind.to_owned(), 1);
    }

    let mut indexed_edges = vec![Vec::<(FileId, LoadMask)>::new(); files.len()];
    for &(src, dst, kind) in raw_edges {
        let s = files.iter().position(|(f, _)| *f == src).expect("src");
        let d = files.iter().position(|(f, _)| *f == dst).expect("dst");
        indexed_edges[s].push((FileId(d as u32), LoadMask::of(load(kind))));
    }
    for row in &mut indexed_edges {
        row.sort_unstable_by_key(|&(dst, _)| dst);
    }
    let graph = IndexedFileGraph {
        files: files.into(),
        table_to_fid: (0..files.len() as u32).collect(),
        edges: indexed_edges,
    };

    let cycles = Cycles::of(&graph);
    let expected = condense(&string_uses);
    let actual_components: Vec<Vec<String>> = cycles
        .condensed
        .components
        .iter()
        .map(|comp| comp.iter().map(|&fid| graph.key(fid).to_owned()).collect())
        .collect();
    assert_eq!(actual_components, expected.components);

    for (idx, targets) in cycles.condensed.edges.iter().enumerate() {
        let expected_targets: Vec<usize> = expected.edges[&idx].iter().copied().collect();
        assert_eq!(targets, &expected_targets);
    }

    let groups: Vec<(Vec<&str>, CycleLoad)> = cycles
        .groups()
        .map(|(_, members)| {
            let names = members.iter().map(|&fid| graph.key(fid)).collect();
            (names, cycles.load_within(members))
        })
        .collect();
    assert_eq!(
        groups,
        vec![(vec!["a.ts", "b.ts", "c.ts"], CycleLoad::Unknown)]
    );

    let eager_only = scc_filtered(&string_uses, true, |kinds| {
        kinds.keys().any(|k| load(k) == Load::Eager)
    });
    assert!(eager_only.is_empty());
}
