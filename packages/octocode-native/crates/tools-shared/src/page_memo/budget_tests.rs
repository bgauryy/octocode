//! Every retained store draws on the one process byte budget
//! ([`octocode_engine::memory::MEMORY`]): no store keeps its own entry count or size
//! limit, no production module leaks heap allocations with `Box::leak` or builds
//! un-governed static `HashMap`/`BTreeMap`/`LruCache` caches, and only the
//! budget's owners build a raw memo or a budget.
use std::path::{Path, PathBuf};

/// Files in `runtime-base` and above (`tools-shared`, `tool-*`, `runtime`, `cli`)
/// allowed to call `Memo::new(` directly.
const UPPER_MEMO_OWNERS: [&str; 3] = [
    "engine/src/memory.rs",
    "runtime-base/src/cache.rs",
    "tools-shared/src/page_memo.rs",
];

/// Files in lower crates (`engine`, `syntax`, `lsp`) allowed to construct
/// `Memo::new(&...MEMORY)` directly (because they sit below `tools-shared`).
const LOWER_MEMO_OWNERS: [&str; 14] = [
    "engine/src/process_env/global_ignore.rs",
    "engine/src/search/walk/rule_files.rs",
    "engine/src/search/trigram_index.rs",
    "syntax/src/grammar/hot_trees.rs",
    "syntax/src/structural/files/kept.rs",
    "syntax/src/signatures/js_oxc/hot_facts.rs",
    "syntax/src/signatures/js_oxc/nesting.rs",
    "lsp/src/managed.rs",
    "lsp/src/pool.rs",
    "lsp/src/config/route.rs",
    "lsp/src/config/invocation/rustup.rs",
    "lsp/src/workspace/cargo/manifest.rs",
    "lsp/src/workspace/includes.rs",
    "lsp/src/transport/push_diagnostics.rs",
];

/// Additional `Memo::new(&...MEMORY)` owners in `runtime-base` below `tools-shared`.
const RUNTIME_BASE_MEMO_OWNERS: [&str; 4] = [
    "runtime-base/src/cache/local_index.rs",
    "providers/src/github/auth/discovery.rs",
    "providers/src/github/auth/home_store.rs",
    "runtime-base/src/contracts/validate/schema/pattern.rs",
];

fn is_memo_owner(crate_rel: &str) -> bool {
    UPPER_MEMO_OWNERS.contains(&crate_rel)
        || LOWER_MEMO_OWNERS.contains(&crate_rel)
        || RUNTIME_BASE_MEMO_OWNERS.contains(&crate_rel)
}

fn is_test_source(crate_rel: &str) -> bool {
    crate_rel.starts_with("test-support/")
        || crate_rel.contains("/test_support")
        || crate_rel.ends_with("/tests.rs")
        || crate_rel.ends_with("_tests.rs")
        || crate_rel.contains("_tests/")
        || crate_rel.contains("/tests/")
        || crate_rel.ends_with("/github_double.rs")
        || crate_rel.ends_with("/measures.rs")
        || crate_rel.ends_with("/parses.rs")
}

/// Allowed byte-read or per-value sample ceilings (not store entry-count caps!)
/// inside files that also own a `Memo` / `PageMemo`.
const ALLOWED_READ_LIMIT_CONSTS: [&str; 4] = [
    "const MAX_GIT_CONFIG_BYTES:",
    "const MAX_TOKEN_BYTES:",
    "const MAX_CARGO_TOML_BYTES:",
    "const MAX_BODIES:",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("source directory") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn all_crate_sources() -> (PathBuf, Vec<PathBuf>) {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates directory")
        .to_path_buf();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&crates)
        .expect("read crates directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("src"))
        .filter(|src| src.is_dir())
        .collect();
    dirs.sort();
    (crates, dirs)
}

/// Where `code` (one line, comments cut) breaks the one-budget rule.
fn breaks(crate_rel: &str, code: &str, names_store: bool, is_test: bool) -> Option<&'static str> {
    for constructor in ["PageMemo::new(", "ScanMemo::new("] {
        if let Some(at) = code.find(constructor)
            && !code[at + constructor.len()..].starts_with(')')
        {
            return Some("a store constructor takes a limit");
        }
    }
    // `Memo::new(` as a whole name: `PageReplayMemo::new(` and `RefMemo::new(` are not `Memo`.
    let raw_memo = ["Memo::new(", "Memo::with_cost_tier(", "Memo::ephemeral("]
        .into_iter()
        .any(|needle| {
            code.match_indices(needle).any(|(at, _)| {
                !code[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|before| before.is_alphanumeric() || before == '_')
            })
        });
    if raw_memo && !is_test && !is_memo_owner(crate_rel) {
        return Some("a raw Memo::new outside the registered MEMORY owners");
    }
    if code.contains("MemoryBudget::new(") && !is_test && crate_rel != "engine/src/memory.rs" {
        return Some("a MemoryBudget::new outside engine/src/memory.rs");
    }
    if !is_test {
        // `node_kinds.rs` interns the fixed compiled-in C tree-sitter grammar
        // symbol names once per grammar so `kind_of<'t>` returns `&'t str`.
        // Every user-, workspace-, or config-dependent value must live in `MEMORY`.
        if code.contains("Box::leak(") && crate_rel != "syntax/src/signatures/node_kinds.rs" {
            return Some("Box::leak in production code bypasses MEMORY and clear_caches");
        }
        if code.contains("LruCache::new(") {
            return Some("standalone LruCache::new bypasses MEMORY");
        }
        let trimmed = code.trim_start();
        if (trimmed.starts_with("static ") || trimmed.starts_with("pub static "))
            && (code.contains("Mutex<HashMap")
                || code.contains("Mutex<std::collections::HashMap")
                || code.contains("Mutex<BTreeMap")
                || code.contains("RwLock<HashMap")
                || code.contains("Mutex<LruCache"))
            && crate_rel != "providers/src/classification/gate.rs"
        {
            return Some("un-governed static collection cache outside MEMORY");
        }
    }
    let trimmed = code.trim_start();
    let declares_limit = ((trimmed.starts_with("const MAX_") || code.contains(" const MAX_"))
        && !ALLOWED_READ_LIMIT_CONSTS
            .iter()
            .any(|allowed| trimmed.starts_with(allowed)))
        || code.contains("MemoLimits");
    // The owner declares the one budget's bounds; no store declares its own.
    (names_store && declares_limit && !UPPER_MEMO_OWNERS.contains(&crate_rel))
        .then_some("a store file declares its own limit")
}

#[test]
fn no_store_sets_its_own_limit_or_bypasses_the_one_budget() {
    let (crates_root, sources) = all_crate_sources();
    assert!(
        sources.len() >= 21,
        "expected all workspace crates, found {}",
        sources.len()
    );
    let mut offenders = Vec::new();
    for src in sources {
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        offenders.extend(store_offenders(&crates_root, files));
    }
    assert!(offenders.is_empty(), "{offenders:#?}");
}

/// What `files` under `crates_root` break of the one-budget rule.
fn store_offenders(crates_root: &Path, files: Vec<PathBuf>) -> Vec<String> {
    let mut offenders = Vec::new();
    for file in files {
        let crate_rel = file
            .strip_prefix(crates_root)
            .expect("under crates")
            .to_string_lossy()
            .replace('\\', "/");
        if crate_rel == "tools-shared/src/page_memo/budget_tests.rs" {
            continue;
        }
        let is_test = is_test_source(&crate_rel);
        let text = std::fs::read_to_string(&file).expect("source");
        let names_store = text.contains("PageMemo") || text.contains("ScanMemo");
        let mut in_cfg_test = false;
        for (index, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or_default();
            if code.trim().starts_with("#[cfg(test)]") || code.trim().starts_with("#[cfg(any(test")
            {
                in_cfg_test = true;
            }
            if let Some(why) = breaks(&crate_rel, code, names_store, is_test || in_cfg_test) {
                offenders.push(format!("{crate_rel}:{}: {why}: {}", index + 1, line.trim()));
            }
        }
    }
    offenders
}

/// Known memory never gives the stores more than an eighth of the host;
/// only an unknown host uses the default budget.
#[test]
fn the_budget_is_an_eighth_of_host_memory_within_its_bounds() {
    use octocode_engine::memory::{DEFAULT_MEMORY_BUDGET, MAX_MEMORY_BUDGET, memory_budget_for};
    const MIB: u64 = 1024 * 1024;
    assert_eq!(memory_budget_for(None), DEFAULT_MEMORY_BUDGET);
    for host_mb in [0, 1, 256, 1024, 4096, u64::MAX / MIB, u64::MAX] {
        let budget = memory_budget_for(Some(host_mb));
        let share = u128::from(host_mb) * u128::from(MIB) / 8;
        assert!(budget as u128 <= share, "{host_mb} MiB: {budget} > {share}");
        assert!(budget <= MAX_MEMORY_BUDGET);
        if share <= MAX_MEMORY_BUDGET as u128 {
            assert_eq!(budget as u128, share);
        }
    }
    assert_eq!(memory_budget_for(Some(u64::MAX)), MAX_MEMORY_BUDGET);
}

/// A tool store's value counts against the budget the engine's own stores
/// share, and leaves it when evicted.
#[test]
fn a_tool_store_draws_on_the_process_budget() {
    let memo = super::PageMemo::<()>::new();
    let weight = 4096;
    let before = octocode_engine::memory::MEMORY.used();
    memo.put("budget-s".into(), "p".into(), weight, ());
    assert!(octocode_engine::memory::MEMORY.used() >= before + weight);
    let (_, held) = memo.contents();
    assert!(held >= weight, "the key bytes count too: {held}");
    memo.evict("budget-s");
    assert_eq!(memo.contents().1, 0);
}
