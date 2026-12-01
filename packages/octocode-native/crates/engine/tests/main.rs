//! Single integration-test binary for `octocode-engine`.
//!
//! Every `tests/*.rs` file is a module here instead of its own test target
//! (`autotests = false`), so `octocode-engine` and `octocode-test-support`
//! link once instead of once per file.

#[path = "../benches/support/frozen_graph.rs"]
mod frozen_graph;

mod fact_admission;
mod graph_benchmark;

/// `autotests = false` means a `tests/*.rs` file missing from the list above
/// would silently never run.
#[test]
fn every_test_file_is_a_module() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let main = std::fs::read_to_string(dir.join("main.rs")).expect("read tests/main.rs");
    for entry in std::fs::read_dir(&dir).expect("read tests/") {
        let path = entry.expect("tests/ entry").path();
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if stem != "main" && path.extension().is_some_and(|ext| ext == "rs") {
            assert!(
                main.contains(&format!("mod {stem};")),
                "tests/{stem}.rs is not declared in tests/main.rs"
            );
        }
    }
}
