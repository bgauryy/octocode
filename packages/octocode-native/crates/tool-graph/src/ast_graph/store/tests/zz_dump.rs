//! TEMPORARY (fix-graph): dumps every call link of the roots in FIX_GRAPH_ROOTS.
use super::super::format::EdgeKind;
use super::super::ingest::{Scan, build_for_ingest, project_graph};
use super::*;
use crate::ast_graph::limits::LIMITS;
use octocode_syntax::signatures::languages::RegistryView;
use std::io::Write as _;

#[test]
fn zz_dump_links() {
    let Some(plan) =
        std::env::var_os("FIX_GRAPH_PLAN").and_then(|p| std::fs::read_to_string(p).ok())
    else {
        return;
    };
    for line in plan.lines().filter(|line| !line.is_empty()) {
        let (root, out) = line.split_once(' ').expect("root out");
        let root = std::fs::canonicalize(root).expect("root");
        let options = IngestOptions {
            path: root.clone(),
            workspace: Some(root.clone()),
            memory_only: true,
            refresh: true,
            exclude: vec![
                "/.octocode".into(),
                "/packages/octocode-benchmark/local".into(),
            ],
            ..Default::default()
        };
        let policy = workspace_policy(&root);
        let security = ContentSecurity::new();
        let scan = Scan {
            cargo: None,
            registry: RegistryView::installed(),
            limits: &LIMITS,
        };
        let Ok(mut built) = build_for_ingest(&options, &policy, &security, &NeverCancel, &scan)
        else {
            panic!("build {root:?}")
        };
        if out.ends_with(".facts") {
            let mut file = std::fs::File::create(out).expect("out");
            for (path, facts) in &built.facts {
                for i in &facts.imports {
                    writeln!(
                        file,
                        "{path} IMPORT {} as {:?} spec {} line {} target {:?} ext {} inline {}",
                        i.imported_name,
                        i.local_name,
                        i.specifier,
                        i.line,
                        i.target,
                        i.external,
                        i.inline
                    )
                    .expect("w");
                }
                for r in &facts.reexports {
                    writeln!(
                        file,
                        "{path} REEXPORT {} as {} line {} target {:?}",
                        r.imported_name, r.local_name, r.line, r.target
                    )
                    .expect("w");
                }
                for d in &facts.declarations {
                    writeln!(
                        file,
                        "{path} DECL {} {} {}..{} parent {:?} owner {:?} proto {} exported {}",
                        d.kind,
                        d.name,
                        d.line,
                        d.end_line,
                        d.parent,
                        d.owner,
                        d.prototype,
                        d.exported
                    )
                    .expect("w");
                }
                for c in &facts.calls {
                    writeln!(file, "{path} CALL {} kind {} line {} caller {:?} term {} bound {:?} recv {:?} {:?}", c.callee, c.kind, c.line, c.caller_id, c.term_binding, c.bound_declaration, c.receiver_type, c.binding).expect("w");
                }
            }
            continue;
        }
        let Ok(projection) = project_graph(
            &mut built,
            &options,
            (&policy, &security),
            None,
            &NeverCancel,
            &LIMITS,
        ) else {
            panic!("project {root:?}")
        };
        let tables = &projection.tables;
        let mut file = std::io::BufWriter::new(std::fs::File::create(out).expect("out"));
        let path = |id: u32| tables.str(tables.nodes[tables.nodes[id as usize].file as usize].key);
        for w in &tables.witnesses {
            let e = w.edge;
            if matches!(e.kind, EdgeKind::Calls | EdgeKind::Inherits) {
                writeln!(
                    file,
                    "L\t{:?}\t{}\t{}\t{}\t{}\t{}\t{:?}\t{}",
                    e.kind,
                    path(e.src),
                    e.line,
                    if matches!(e.kind, EdgeKind::Inherits) {
                        ""
                    } else {
                        tables.str(w.occurrence)
                    },
                    tables.str(tables.nodes[e.src as usize].key),
                    tables.str(tables.nodes[e.dst as usize].key),
                    e.confidence,
                    tables.str(e.detail),
                )
                .expect("write");
            }
        }
        for u in tables
            .unresolved
            .iter()
            .filter(|u| u.relation == EdgeKind::Calls)
        {
            writeln!(
                file,
                "U\t{:?}\t{}\t{}\t{}\t{}\t{}\t{}",
                u.relation,
                path(u.src),
                u.line,
                tables.str(u.occurrence),
                tables.str(tables.nodes[u.src as usize].key),
                tables.str(u.callee),
                tables.str(u.reason),
            )
            .expect("write");
        }
        println!(
            "{root:?} sites {} linked {}",
            projection.calls.sites, projection.calls.linked
        );
    }
}
