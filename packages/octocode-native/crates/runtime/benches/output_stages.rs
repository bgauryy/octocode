//! Request and output stage benchmark: what one call costs around its tool.
//!
//! On real pages (localSearch's own sources copied into a fixture workspace)
//! it times:
//! - reading a canonical request: `normalized_input` (the repairs, none of
//!   which it needs) beside `prepare_rows` (the validation that follows);
//! - per page, the output gate (`Sanitized` deserialization runs the same
//!   `ContentSecurity::seal_output` a tool result passes), validation against
//!   the tool's output contract, and serializing, as the size reference;
//! - whole five-query calls with caching off, on both channels, as one page
//!   and as the first of several.
//!
//! Each line prints the median and the minimum of the samples, in µs; the
//! minimum is the steadier figure on a loaded machine.
//!
//! Run: `cargo bench -p octocode-native --bench output_stages`.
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
use octocode_runtime_base::contracts::{normalized_input, prepare_rows, validate_output};
use octocode_runtime_base::security::Sanitized;
use serde::Deserialize;
use serde_json::{Value, json};
use support::Workspace;

const SAMPLES: usize = 400;
/// Whole calls read files, so they cost more than a stage does.
const CALL_SAMPLES: usize = 100;
/// Holds every page this benchmark times whole.
const ONE_PAGE: u64 = 200_000;
/// Splits every five-query reply.
const MANY_PAGES: u64 = 4_000;

/// Copy every `.rs` file under `from` into the workspace at `to`.
fn copy_sources(workspace: &Workspace, from: &Path, to: &str) {
    for entry in std::fs::read_dir(from).expect("source dir") {
        let path = entry.expect("entry").path();
        let name = path
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        if path.is_dir() {
            copy_sources(workspace, &path, &format!("{to}/{name}"));
        } else if name.ends_with(".rs") {
            workspace.write(&format!("{to}/{name}"), std::fs::read(&path).expect("read"));
        }
    }
}

/// One call's reply. Its rows must have succeeded: a refusal is a cheap page
/// that says nothing about a real one.
async fn call(runtime: &ToolRuntime, tool: &str, request: Value, channel: Channel) -> Value {
    let admission = runtime.admit("bench".into()).expect("admitted");
    let reply = runtime
        .execute(admission, tool.into(), request, channel)
        .await
        .expect("tool call")
        .structured_content
        .into_value();
    let rows = reply["results"].as_array().expect("results");
    assert!(
        !rows.is_empty()
            && rows
                .iter()
                .all(|row| row["data"].get("errorCode").is_none()),
        "{tool}: {reply}"
    );
    reply
}

fn request(queries: &[Value], length: u64) -> Value {
    json!({"queries": queries, "responseChars": length})
}

fn report(label: &str, mut samples: Vec<Duration>) {
    samples.sort();
    let micros = |at: Duration| at.as_secs_f64() * 1e6;
    println!(
        "| {label} | {:.1} | {:.1} |",
        micros(samples[samples.len() / 2]),
        micros(samples[0])
    );
}

fn table(title: &str, unit: &str) {
    println!("\n{title}\n| {unit} | median µs | min µs |\n|---|---|---|");
}

fn time(label: &str, mut run: impl FnMut()) {
    for _ in 0..SAMPLES / 10 {
        run();
    }
    let samples = (0..SAMPLES)
        .map(|_| {
            let started = Instant::now();
            run();
            started.elapsed()
        })
        .collect();
    report(label, samples);
}

/// Times reading `request`, which is canonical: no repair is stated.
fn reading(name: &str, tool: &str, request: &Value) {
    let (read, notes) = normalized_input(tool, request.clone());
    assert!(notes.is_empty(), "{read} {notes:?}");
    table(&format!("{name}: {tool} request"), "stage");
    time("clone (included below)", || {
        std::hint::black_box(request.clone());
    });
    time("normalize", || {
        std::hint::black_box(normalized_input(tool, request.clone()));
    });
    time("validate rows", || {
        std::hint::black_box(prepare_rows(tool, request.clone()).expect("valid request"));
    });
}

/// Times whole calls on `runtime`, whose caching is off.
async fn calls(runtime: &ToolRuntime, name: &str, tool: &str, queries: &[Value]) {
    table(&format!("{name}: {tool} call, caching off"), "reply");
    for (channel, spoken) in [(Channel::Cli, "CLI"), (Channel::Mcp, "MCP")] {
        for (length, pages) in [
            (ONE_PAGE, "one page"),
            (MANY_PAGES, "first of several pages"),
        ] {
            let request = request(queries, length);
            let reply = call(runtime, tool, request.clone(), channel).await;
            assert_eq!(
                reply.get("next").is_some(),
                length == MANY_PAGES,
                "{tool} {spoken} {length}: {reply}"
            );
            let mut samples = Vec::with_capacity(CALL_SAMPLES);
            for _ in 0..CALL_SAMPLES {
                let request = request.clone();
                let started = Instant::now();
                std::hint::black_box(call(runtime, tool, request, channel).await);
                samples.push(started.elapsed());
            }
            report(
                &format!("{spoken}, {pages}, {} bytes", reply.to_string().len()),
                samples,
            );
        }
    }
}

fn stages(name: &str, tool: &str, page: &Value) {
    let chars = page.to_string().len();
    table(&format!("{name}: {tool} page, {chars} bytes"), "stage");
    time("output gate", || {
        std::hint::black_box(Sanitized::deserialize(page).expect("sealed"));
    });
    time("validate output", || {
        validate_output(tool, page).expect("valid output");
    });
    time("serialize", || {
        std::hint::black_box(page.to_string());
    });
}

fn main() {
    let workspace = Workspace::new();
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tool-local/src/local_search");
    copy_sources(&workspace, &sources, "src");
    let root = workspace
        .write("src/.keep", "")
        .parent()
        .expect("root")
        .to_owned();
    let root = root.to_string_lossy().into_owned();
    let read = format!("{root}/layout.rs");
    let tokio = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let search_for = |text: &str| json!({"rgCommand": format!("rg -F '{text}' '{root}'")});
    let searches: Vec<Value> = ["struct ", "impl ", "enum ", "match ", "const "]
        .iter()
        .map(|text| search_for(text))
        .collect();
    let shapes: Vec<Value> = [
        "struct_item",
        "impl_item",
        "enum_item",
        "match_expression",
        "const_item",
    ]
    .iter()
    .map(|kind| json!({"operation": "match", "path": root, "rule": {"kind": kind}}))
    .collect();
    for (tool, queries) in [("localSearch", &searches), ("structureSearch", &shapes)] {
        reading("one query", tool, &request(&queries[..1], ONE_PAGE));
        reading("five queries", tool, &request(queries, ONE_PAGE));
    }
    tokio.block_on(async {
        let runtime = workspace.runtime(&[("OCTOCODE_CACHE", "false".into())]);
        let page = async |tool, query| {
            call(&runtime, tool, request(&[query], ONE_PAGE), Channel::Cli).await
        };
        let search = page("localSearch", search_for("let ")).await;
        let fetch = page("localFetch", json!({"path": read})).await;
        stages("search", "localSearch", &search);
        stages("fetch", "localFetch", &fetch);
        calls(&runtime, "five queries", "localSearch", &searches).await;
        calls(&runtime, "five queries", "structureSearch", &shapes).await;
        runtime.close().await;
    });
}
