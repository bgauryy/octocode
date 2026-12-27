#![expect(
    clippy::expect_used,
    reason = "benchmark setup fails loudly on a broken fixture"
)]
//! Micro-benchmarks for the structural (AST) search hot path.
//!
//! `structuralSearchDetailed` is the synchronous public entry point that drives
//! the whole matcher pipeline for one file: tree-sitter parse of the source +
//! pattern compilation + `match_multi_capture` walk over every node. Parse time
//! dominates on small inputs, so we sweep three realistic TypeScript sizes to
//! separate fixed parse cost from per-node match cost. A regression inside the
//! matcher core is invisible to the end-to-end CLI benchmarks (process noise) — this is
//! the only place it shows up as pure-Rust latency.

use std::hint::black_box;
use std::time::Duration;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use octocode_syntax::signatures::extract_declarations_document;
use octocode_syntax::signatures::extract_graph_facts;
use octocode_syntax::structural::search_detailed;

/// Build a realistic TypeScript module of roughly `blocks` service methods,
/// each with a `console.log(...)` call site the pattern will match, plus enough
/// surrounding syntax (types, control flow, awaits) to give the parser real
/// work rather than a trivial one-liner.
fn typescript_source(blocks: usize) -> String {
    let mut out = String::from(
        "import { Logger } from './logger';\nimport type { User, Session } from './types';\n\n",
    );
    for i in 0..blocks {
        out.push_str(&format!(
            "export async function handleRequest{i}(user: User, session: Session): Promise<number> {{\n  \
             const items = user.items.filter((it) => it.active && it.count > {i});\n  \
             let total = 0;\n  \
             for (const item of items) {{\n    \
             total += item.count * {i};\n    \
             console.log(`processed ${{item.id}} for user ${{user.id}}`);\n  \
             }}\n  \
             if (total > {i}) {{\n    \
             console.log('threshold exceeded', total);\n  \
             }}\n  \
             return total;\n\
             }}\n\n"
        ));
    }
    out
}

fn bench_structural_search(c: &mut Criterion) {
    let pattern = "console.log($MSG)";
    let combined_rule = serde_json::json!({
        "kind": "call_expression",
        "pattern": "console.log($MSG)"
    });
    let keyword_pattern = "await $EXPR";
    let mut group = c.benchmark_group("structural_search_ts");
    for &blocks in &[8_usize, 60, 240] {
        let source = typescript_source(blocks);
        group.throughput(Throughput::Bytes(source.len() as u64));
        // Cold: bypasses HOT_TREES so every iteration measures real Tree-sitter
        // parsing + compilation + matching.
        group.bench_with_input(
            BenchmarkId::new("cold_pattern", format!("{}B", source.len())),
            &source,
            |b, source| {
                b.iter(|| {
                    octocode_io::memo::with_cache_bypass(true, || {
                        let result = search_detailed(
                            black_box(source.as_str()),
                            black_box("service.ts"),
                            None,
                            black_box(Some(pattern)),
                            black_box(None),
                        );
                        black_box(result.matches.len())
                    })
                });
            },
        );
        // Warm: exercises HOT_TREES O(1) tree clone + bottom-up memmem matching.
        group.bench_with_input(
            BenchmarkId::new("warm_pattern", format!("{}B", source.len())),
            &source,
            |b, source| {
                b.iter(|| {
                    let result = search_detailed(
                        black_box(source.as_str()),
                        black_box("service.ts"),
                        None,
                        black_box(Some(pattern)),
                        black_box(None),
                    );
                    black_box(result.matches.len())
                });
            },
        );
        // Warm combined rule (`kind` + `pattern`) hitting generalized bottom-up memmem.
        group.bench_with_input(
            BenchmarkId::new("warm_combined_rule", format!("{}B", source.len())),
            &source,
            |b, source| {
                b.iter(|| {
                    let result = search_detailed(
                        black_box(source.as_str()),
                        black_box("service.ts"),
                        None,
                        black_box(None),
                        black_box(Some(&combined_rule)),
                    );
                    black_box(result.matches.len())
                });
            },
        );
        // Warm keyword-only pattern hitting non-identifier `required_literal` memmem.
        group.bench_with_input(
            BenchmarkId::new("warm_keyword_pattern", format!("{}B", source.len())),
            &source,
            |b, source| {
                b.iter(|| {
                    let result = search_detailed(
                        black_box(source.as_str()),
                        black_box("service.ts"),
                        None,
                        black_box(Some(keyword_pattern)),
                        black_box(None),
                    );
                    black_box(result.matches.len())
                });
            },
        );
    }
    group.finish();
}

fn bench_exported_declarations(c: &mut Criterion) {
    let mut group = c.benchmark_group("declaration_exports");
    group.sample_size(10);
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(2));
    for count in [1_000, 20_000] {
        let source = (0..count)
            .map(|i| format!("export function fn{i}(value: number) {{ return value + {i}; }}\n"))
            .collect::<String>();
        group.throughput(Throughput::Elements(count));
        group.bench_with_input(BenchmarkId::from_parameter(count), &source, |b, source| {
            b.iter(|| {
                let facts = extract_declarations_document(black_box(source), "exports.ts")
                    .expect("valid exported declarations");
                assert_eq!(facts.declarations.len(), count as usize);
                black_box(facts)
            });
        });
    }
    group.finish();
}

fn rust_source(blocks: usize) -> String {
    let mut out = String::from("use std::collections::HashMap;\n\n");
    for i in 0..blocks {
        out.push_str(&format!(
            "/// Handler {i}.\npub fn handle{i}(map: &HashMap<String, u32>) -> u32 {{\n    \
             let total = map.values().sum::<u32>();\n    \
             helper{i}(total)\n\
             }}\n\nfn helper{i}(value: u32) -> u32 {{\n    value + {i}\n}}\n\n"
        ));
    }
    out
}

fn bench_graph_facts(c: &mut Criterion) {
    let mut group = c.benchmark_group("graph_facts");
    group.sample_size(10);
    group.warm_up_time(Duration::from_millis(500));
    group.measurement_time(Duration::from_secs(2));
    for (label, file, source) in [
        ("oxc_ts_1000", "service.ts", typescript_source(1_000)),
        ("tree_sitter_rs_2000", "service.rs", rust_source(2_000)),
    ] {
        group.bench_with_input(BenchmarkId::from_parameter(label), &source, |b, source| {
            b.iter(|| black_box(extract_graph_facts(black_box(source), file).expect("facts")));
        });
    }
    group.finish();
}

criterion_group!(
    benches,
    bench_structural_search,
    bench_exported_declarations,
    bench_graph_facts
);
criterion_main!(benches);
