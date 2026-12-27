//! Page-replay benchmark for the runtime's saved response pages.
//!
//! For each workload (a batch of local rows whose reply pages) it measures, on
//! one warm runtime with persistent storage. The reads' one-line files are cut
//! into display pages that the store saves ([`support::display`]); a search
//! walks its own pages and saves none, so each of its pages reads the source.
//! Per saved workload:
//! - page 1: execution plus saving the response;
//! - a replayed page: the continuation (`next.input`, a cursor) served from the
//!   saved response;
//! - a recomputed page: the same continuation after the saved responses were
//!   deleted from the store, so its rows run again.
//!
//! A walking workload prints page 1 and its continuation only.
//!
//! Each reply's rows must have succeeded: a refusal is a cheap reply that says
//! nothing about a real page, so the benchmark panics on one.
//!
//! Run: `cargo bench -p octocode-native --bench page_replay`.
//!
//! Profile the replay path alone: `PAGE_REPLAY_PROFILE=<n>` serves the same
//! continuation `n` times per workload and skips the other measurements, e.g.
//! `PAGE_REPLAY_PROFILE=300 samply record <bench binary built with
//! --profile profiling>`.
#![expect(clippy::expect_used, reason = "benchmark setup")]

#[expect(
    dead_code,
    unused_imports,
    reason = "shared integration-test fixture; the benchmark uses part of it"
)]
#[expect(
    unreachable_pub,
    reason = "a benchmark crate has no API: the fixture's `pub` items serve its own modules"
)]
#[path = "../tests/support/mod.rs"]
mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use octocode_native::runtime::{Channel, ToolRuntime};
use serde_json::{Value, json};
use support::{Workspace, assert_cursor_only, display};

const ITERATIONS: usize = 25;
/// Small enough that every workload pages.
const PAGE_CHARS: u64 = 600;

struct Workload {
    name: &'static str,
    tool: &'static str,
    queries: Vec<Value>,
    /// Whether the store saves the reply, so a continuation can replay it.
    saved: bool,
}

struct Measured {
    name: &'static str,
    /// Bytes of the first page's reply.
    page_bytes: usize,
    page_one: Vec<Duration>,
    replayed: Vec<Duration>,
    recomputed: Vec<Duration>,
}

fn workloads(root: &str, files: &[String]) -> Vec<Workload> {
    let reads = |count: usize| -> Vec<Value> {
        files[..count]
            .iter()
            .map(|file| display::query(Path::new(file)))
            .collect()
    };
    vec![
        Workload {
            name: "localFetch 1 row",
            tool: "localFetch",
            queries: reads(1),
            saved: true,
        },
        Workload {
            name: "localFetch 5 rows",
            tool: "localFetch",
            queries: reads(5),
            saved: true,
        },
        Workload {
            name: "localSearch 5 rows (walks its own pages)",
            tool: "localSearch",
            queries: (0..5)
                .map(|i| json!({"rgCommand": format!("rg -F 'needle ünï {i:03}' '{root}'")}))
                .collect(),
            saved: false,
        },
    ]
}

/// One call's reply and its time. Its rows must have succeeded: a refusal is a
/// cheap page that says nothing about a real one.
async fn call(runtime: &ToolRuntime, tool: &str, request: Value) -> (Value, Duration) {
    let started = Instant::now();
    let admission = runtime.admit("bench".into()).expect("admitted");
    let reply = runtime
        .execute(admission, tool.into(), request, Channel::Cli)
        .await
        .expect("tool call")
        .structured_content
        .into_value();
    let elapsed = started.elapsed();
    let rows = reply["results"].as_array().expect("results");
    assert!(
        !rows.is_empty()
            && rows
                .iter()
                .all(|row| row["data"].get("errorCode").is_none()),
        "{tool}: {reply}"
    );
    (reply, elapsed)
}

/// The first page of `workload` and the input that continues it.
async fn first_page(runtime: &ToolRuntime, workload: &Workload) -> (Value, Duration, Value) {
    let request = json!({"queries": workload.queries, "responseChars": PAGE_CHARS});
    let (page, elapsed) = call(runtime, workload.tool, request).await;
    let next = page["next"]["input"].clone();
    assert_cursor_only(&next);
    (page, elapsed, next)
}

/// Delete every saved response, as a store under memory pressure does.
fn evict(saved: &Path) {
    for entry in std::fs::read_dir(saved).expect("saved responses").flatten() {
        std::fs::remove_file(entry.path()).expect("evict entry");
    }
}

async fn measure(runtime: &ToolRuntime, workload: &Workload, saved: &Path) -> Measured {
    let mut measured = Measured {
        name: workload.name,
        page_bytes: 0,
        page_one: Vec::new(),
        replayed: Vec::new(),
        recomputed: Vec::new(),
    };
    for _ in 0..ITERATIONS {
        let (page, elapsed, next) = first_page(runtime, workload).await;
        measured.page_one.push(elapsed);
        measured.page_bytes = page.to_string().len();

        let (replayed, elapsed) = call(runtime, workload.tool, next.clone()).await;
        assert!(
            replayed["results"] != page["results"],
            "{}: the continuation is the next page",
            workload.name
        );
        measured.replayed.push(elapsed);

        if !workload.saved {
            continue;
        }
        assert!(
            saved.is_dir(),
            "{}: the store saved the response",
            workload.name
        );
        evict(saved);
        let (recomputed, elapsed) = call(runtime, workload.tool, next).await;
        assert_eq!(
            recomputed["results"], replayed["results"],
            "{}: recomputing reproduces the replayed page",
            workload.name
        );
        measured.recomputed.push(elapsed);
    }
    measured
}

/// Replay-only loop for a sampling profiler: one page 1, then `repeats`
/// continuations served from the saved response.
async fn replay_only(runtime: &ToolRuntime, workload: &Workload, repeats: usize) {
    let (_, _, next) = first_page(runtime, workload).await;
    for _ in 0..repeats {
        std::hint::black_box(call(runtime, workload.tool, next.clone()).await);
    }
}

fn median(samples: &[Duration]) -> f64 {
    let mut ms: Vec<f64> = samples.iter().map(|d| d.as_secs_f64() * 1e3).collect();
    ms.sort_by(f64::total_cmp);
    ms[ms.len() / 2]
}

fn main() {
    let workspace = Workspace::new();
    let files: Vec<String> = (0..5)
        .map(|i| {
            let path = workspace.write(&format!("data/line{i}.txt"), display::line());
            path.to_string_lossy().into_owned()
        })
        .collect();
    let root = workspace
        .workspace
        .join("data")
        .to_string_lossy()
        .into_owned();
    let saved = workspace.home.join("tmp/response-pages");
    let storage = [("OCTOCODE_STORAGE_MODE", "persistent".to_owned())];

    let tokio = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    if let Some(repeats) = std::env::var("PAGE_REPLAY_PROFILE")
        .ok()
        .and_then(|value| value.parse().ok())
    {
        tokio.block_on(async {
            let runtime = workspace.runtime(&storage);
            for workload in workloads(&root, &files) {
                replay_only(&runtime, &workload, repeats).await;
            }
            runtime.close().await;
        });
        return;
    }
    let results: Vec<Measured> = tokio.block_on(async {
        let runtime = workspace.runtime(&storage);
        let mut results = Vec::new();
        for workload in workloads(&root, &files) {
            results.push(measure(&runtime, &workload, &saved).await);
        }
        runtime.close().await;
        results
    });

    println!("page replay, median of {ITERATIONS} (ms)");
    println!(
        "| workload | page 1 bytes | page 1 | replayed page | recomputed page | replay saves |"
    );
    println!("|---|---|---|---|---|---|");
    for m in results.iter().filter(|m| !m.recomputed.is_empty()) {
        let (hit, miss) = (median(&m.replayed), median(&m.recomputed));
        println!(
            "| {} | {} | {:.3} | {:.3} | {:.3} | {:.1}% |",
            m.name,
            m.page_bytes,
            median(&m.page_one),
            hit,
            miss,
            100.0 * (1.0 - hit / miss)
        );
    }
    println!();
    println!("own-walk pages, median of {ITERATIONS} (ms)");
    println!("| workload | page 1 bytes | page 1 | continuation |");
    println!("|---|---|---|---|");
    for m in results.iter().filter(|m| m.recomputed.is_empty()) {
        println!(
            "| {} | {} | {:.3} | {:.3} |",
            m.name,
            m.page_bytes,
            median(&m.page_one),
            median(&m.replayed)
        );
    }
}
