#![expect(
    clippy::expect_used,
    reason = "benchmark setup fails loudly on a broken fixture"
)]
//! High-hit parallel search benchmark: many matched files across many
//! directories, so per-file result collection (not regex evaluation) is a
//! visible share of the runtime. Guards the worker-local collection path in
//! `search/text_search/collect.rs::collect`.

use criterion::{Criterion, criterion_group, criterion_main};
use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use octocode_engine::search::text_search::TextSearchPathFilter;
use octocode_engine::search::text_search::search_cancellable;
use octocode_engine::types::{PatternSyntax, SourceValues, TextSearchOptions};

struct AllowAll;
impl TextSearchPathFilter for AllowAll {
    fn allows(&self, _: &Path, _: bool) -> bool {
        true
    }
}

const FILES: usize = 3_000;
const MATCHING_LINES: usize = 20;

/// Build (once) a persistent fixture tree of `FILES` files, every one of which
/// matches the benchmark pattern.
fn fixture_tree() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../..")
        .join(".octocode/tmp/bench")
        .join(format!("search-{FILES}x{MATCHING_LINES}"));
    let marker = root.join(".complete");
    if marker.exists() {
        return root;
    }
    let _ = fs::remove_dir_all(&root);
    let mut body = String::new();
    for line in 0..MATCHING_LINES {
        body.push_str(&format!("const needle_{line} = {line};\n"));
        body.push_str("const other = 0;\n");
    }
    for index in 0..FILES {
        let dir = root.join(format!("d{}", index / 100));
        fs::create_dir_all(&dir).expect("bench fixture dir");
        fs::write(dir.join(format!("f{index}.ts")), &body).expect("bench fixture file");
    }
    fs::write(&marker, b"ok").expect("bench fixture marker");
    root
}

fn high_hit_search(criterion: &mut Criterion) {
    let root = fixture_tree();
    let path = root.display().to_string();
    // `_digest` also hashes every kept file (a second whole-file read after
    // its search), as localSearch asks (its page cache keeps those digests);
    // `_deferred` keeps anchors and digests instead of snippets, as
    // localSearch does.
    for (name, values) in [
        ("text_high_hit_collect", SourceValues::Owned),
        ("text_high_hit_collect_digest", SourceValues::Hashed),
        ("text_high_hit_collect_deferred", SourceValues::Deferred),
    ] {
        criterion.bench_function(name, |bencher| {
            bencher.iter(|| {
                let result = search_cancellable(
                    TextSearchOptions {
                        path: path.clone(),
                        pattern: "needle".to_owned(),
                        syntax: PatternSyntax::Literal,
                        values,
                        ..Default::default()
                    },
                    Arc::new(AllowAll),
                    &|| false,
                )
                .expect("bench search");
                black_box(result)
            });
        });
    }
}

fn sparse_trigram_search(criterion: &mut Criterion) {
    let root = fixture_tree();
    let path = root.display().to_string();
    // Warm the in-memory trigram index once so sparse/zero-hit benchmarks
    // measure Bloom + HirTrigramQuery + PCRE2 trigram filtering.
    let _ = search_cancellable(
        TextSearchOptions {
            path: path.clone(),
            pattern: "warm_trigram_seed_absent_xyz".to_owned(),
            syntax: PatternSyntax::Literal,
            ..Default::default()
        },
        Arc::new(AllowAll),
        &|| false,
    );

    for (name, syntax, pattern, whole_word) in [
        (
            "text_sparse_trigram_whole_word",
            PatternSyntax::Regex,
            "authenticate_session_absent_q9",
            Some(true),
        ),
        (
            "text_sparse_trigram_inner_literal",
            PatternSyntax::Regex,
            r"fn\s+authenticate_session_absent_q9\(",
            None,
        ),
        (
            "text_sparse_trigram_pcre2_lookaround",
            PatternSyntax::Pcre2,
            r"(?<=const\s)authenticate_session_absent_q9(?!_mock)",
            None,
        ),
    ] {
        criterion.bench_function(name, |bencher| {
            bencher.iter(|| {
                let result = search_cancellable(
                    TextSearchOptions {
                        path: path.clone(),
                        pattern: pattern.to_owned(),
                        syntax,
                        whole_word,
                        ..Default::default()
                    },
                    Arc::new(AllowAll),
                    &|| false,
                )
                .expect("sparse trigram bench search");
                black_box(result)
            });
        });
    }
}

criterion_group!(benches, high_hit_search, sparse_trigram_search);
criterion_main!(benches);
