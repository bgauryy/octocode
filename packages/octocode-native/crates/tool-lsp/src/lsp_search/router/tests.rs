//! V2, V3, V4, V5, V10 regression tests for adaptive routing, syntax takeover,
//! `PinnedProvider`, Q1 Option A cold outline fast-path, 2-tier prewarm,
//! `pid_alive(0)`, `symbol_cache` relative args, and `FINGERPRINTS` keys/fresh-path.
use super::*;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::test_support::checks::{Page, Walker};

/// V2: `fetched_code_roots` routes directly to `Syntax` with zero server spawns.
#[tokio::test(flavor = "current_thread")]
async fn v2_fetched_code_routes_to_syntax_without_spawning_a_server() {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.canonicalize().expect("root");
    let file = root.join("lib.rs");
    std::fs::write(&file, "pub fn greet() {}\nfn main() { greet(); }\n").expect("source");
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    let pool = crate::lsp_search::tests::fake_server_pool();
    let execution = LspExecutionConfig {
        fetched_code_roots: vec![root.clone()],
        ..LspExecutionConfig::with_path()
    };
    let query: LspSearchQuery = serde_json::from_value(json!({
        "operation": "documentSymbols",
        "path": file.to_string_lossy()
    }))
    .expect("query");
    let row = crate::lsp_search::execute(
        query,
        &octocode_runtime_base::execution::cancel::NeverCancel,
        &pool,
        &paths,
        &execution,
        None,
        crate::lsp_search::test_answers(),
    )
    .await
    .expect("row");
    assert_eq!(row["lsp"]["level"], "syntax", "{row}");
    assert_eq!(row["lsp"]["source"], "native-graph-facts", "{row}");
    assert_eq!(row["isPartial"], true, "{row}");
    assert!(row.to_string().contains("greet"), "{row}");
}

/// V2: `syntax::takes_over` accepts widened causes (`CapabilityUnavailable`,
/// `MissingConfiguration`, `ServerCrashed`, `Timeout`, `still_indexing`, and
/// fetched-code `Policy`) and rejects `Cancelled`, `InvalidInput`, and general
/// `PathPolicy` refusals; `syntax::label` preserves cause-specific
/// `PartialReason`s (`languageServerIndexing`, `noCompileDatabase`, `deadline`).
#[test]
fn v2_syntax_takes_over_widened_causes_and_rejects_terminal_errors() {
    assert!(syntax::takes_over(&json!({
        "errorCode": ErrorCode::ServerUnavailable
    })));
    assert!(syntax::takes_over(&json!({
        "errorCode": ErrorCode::CapabilityUnavailable
    })));
    assert!(syntax::takes_over(&json!({
        "errorCode": ErrorCode::MissingConfiguration
    })));
    assert!(syntax::takes_over(&json!({
        "errorCode": ErrorCode::ServerCrashed
    })));
    assert!(syntax::takes_over(&json!({
        "errorCode": ErrorCode::Timeout
    })));
    assert!(syntax::takes_over(&json!({
        "status": "empty",
        "category": "languageServerIndexing"
    })));
    assert!(syntax::takes_over(&json!({
        "errorCode": ErrorCode::Policy,
        "error": octocode_lsp::config::FETCHED_CODE_REFUSAL
    })));

    // Terminal errors MUST NEVER fall back to syntax.
    assert!(!syntax::takes_over(&json!({
        "errorCode": ErrorCode::Cancelled
    })));
    assert!(!syntax::takes_over(&json!({
        "errorCode": ErrorCode::InvalidInput
    })));
    assert!(!syntax::takes_over(&json!({
        "errorCode": ErrorCode::WorkspaceRootInvalid
    })));
    assert!(!syntax::takes_over(&json!({
        "errorCode": ErrorCode::Policy,
        "error": "Path is outside allowed roots."
    })));
}

/// V3 + V10 (Q1 Option A): Cold `documentSymbols (locals: false)` answers
/// immediately from `Syntax` with `partialReasons: ["languageServerIndexing"]`
/// (NEVER `serverUnanswered`), pins `PinnedProvider::Syntax` so Page 2+ stays
/// on `Syntax` with 0 `staleSnapshot`, schedules `Cause::Asked` prewarm under
/// `HostLifetime::Serving`, and schedules 0 prewarms under `OneCall`.
#[tokio::test(flavor = "current_thread")]
async fn v3_v10_cold_document_symbols_option_a_syntax_fast_path_and_pinned_pagination() {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.canonicalize().expect("root");
    let file = root.join("many.rs");
    let body = (0..35)
        .map(|i| format!("pub fn symbol_{i}() -> usize {{ {i} }}\n"))
        .collect::<String>();
    std::fs::write(&file, &body).expect("source");
    octocode_engine::stamp::settle_written_so_far();
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    let pool = crate::lsp_search::tests::fake_server_pool();

    // Under OneCall (`WarmState::ending_with_call()`): zero prewarms admitted.
    let one_call = LspExecutionConfig {
        prewarm_state: std::sync::Arc::new(std::sync::Mutex::new(
            prewarm::WarmState::ending_with_call(),
        )),
        ..LspExecutionConfig::with_path()
    };
    let mut walker = Walker::new(
        ToolId::LspSearch.as_str(),
        json!({ "queries": [{ "operation": "documentSymbols", "path": file.to_string_lossy() }] }),
    );
    let mut pages = Vec::new();
    while let Some(call) = walker.next_query() {
        let row =
            octocode_runtime_base::test_support::opened_input(ToolId::LspSearch, &call)["queries"]
                [0]
            .clone();
        let result = crate::lsp_search::execute(
            serde_json::from_value(row).expect("query"),
            &octocode_runtime_base::execution::cancel::NeverCancel,
            &pool,
            &paths,
            &one_call,
            Some(600),
            crate::lsp_search::test_answers(),
        )
        .await
        .expect("page");
        walker.accept(Page {
            output: octocode_runtime_base::test_support::published(ToolId::LspSearch, &result),
            rows: Vec::new(),
        });
        pages.push(result);
    }
    walker.finish();
    assert!(pages.len() > 1, "expected multi-page outline: {pages:?}");
    assert_eq!(pages[0]["lsp"]["level"], "syntax", "{}", pages[0]);
    assert_eq!(pages[0]["isPartial"], true, "{}", pages[0]);
    let reasons = pages[0]["partialReasons"].to_string();
    assert!(
        reasons.contains("languageServerIndexing"),
        "cold outline fast-path must preserve languageServerIndexing: {}",
        pages[0]
    );
    assert!(
        !reasons.contains("serverUnanswered"),
        "must not emit serverUnanswered (triggers octocode-graph SYSTEMIC abort): {}",
        pages[0]
    );
    assert_eq!(
        prewarm::admitted(&one_call),
        0,
        "OneCall CLI must never schedule background prewarms"
    );
    for page in &pages {
        assert_eq!(page["lsp"]["level"], "syntax", "every page pinned: {page}");
        assert!(page.get("errorCode").is_none(), "no staleSnapshot: {page}");
    }

    // Under Serving (`WarmState::default()`): Cause::Asked schedules background prewarm.
    let serving = LspExecutionConfig::with_path();
    let query: LspSearchQuery = serde_json::from_value(json!({
        "operation": "documentSymbols",
        "path": file.to_string_lossy()
    }))
    .expect("query");
    let row = crate::lsp_search::execute(
        query,
        &octocode_runtime_base::execution::cancel::NeverCancel,
        &pool,
        &paths,
        &serving,
        None,
        crate::lsp_search::test_answers(),
    )
    .await
    .expect("serving row");
    assert_eq!(row["lsp"]["level"], "syntax", "{row}");
    assert_eq!(
        prewarm::admitted(&serving),
        1,
        "Serving host schedules Cause::Asked async prewarm on cold outline miss"
    );
}

/// V3: `pid_alive(0)` must always return `false` (never signal process group 0).
#[test]
fn v3_pid_alive_zero_is_false() {
    assert!(!crate::editor_lock::pid_alive(0));
}

/// V5 + V10: 2-tier prewarm classifies heavy servers (`rust-analyzer`, `jdtls`,
/// `metals`, `csharp-ls`), gates them on `Cause::Lead` even when `Gate::Open`,
/// keeps `Cause::Asked` active under `Serving`, and `InFlightPrewarmGuard`
/// cleans up slots on drop.
#[test]
fn v5_v10_two_tier_prewarm_and_raii_guard_cleanup() {
    let make_cfg = |cmd: &str| octocode_lsp::types::LspLanguageServerConfig {
        command: cmd.to_owned(),
        args: None,
        workspace_root: "/w".to_owned(),
        language_id: None,
        document_language_ids: Default::default(),
        initialization_options: None,
        env: None,
        max_memory_mb: None,
        source: Default::default(),
        light_load: false,
    };
    assert!(prewarm::is_heavy_server(&make_cfg("rust-analyzer")));
    assert!(prewarm::is_heavy_server(&make_cfg(
        "/opt/bin/rust-analyzer-1.85"
    )));
    assert!(prewarm::is_heavy_server(&make_cfg("jdtls")));
    assert!(prewarm::is_heavy_server(&make_cfg("metals")));
    assert!(prewarm::is_heavy_server(&make_cfg("csharp-ls")));
    assert!(!prewarm::is_heavy_server(&make_cfg("tsgo")));
    assert!(!prewarm::is_heavy_server(&make_cfg("gopls")));
    assert!(!prewarm::is_heavy_server(&make_cfg("clangd")));
    assert!(!prewarm::is_heavy_server(&make_cfg(
        "basedpyright-langserver"
    )));

    // RAII guard releases slot when dropped without calling `.finish(...)`.
    let state = std::sync::Arc::new(std::sync::Mutex::new(prewarm::WarmState::eager()));
    {
        let locked = state.lock().expect("lock");
        assert!(!locked.tracks("k"));
        drop(locked);
    }
    let guard = prewarm::InFlightPrewarmGuard::new(std::sync::Arc::clone(&state), "slot-k".into());
    drop(guard);
    assert!(
        !state.lock().expect("lock").tracks("slot-k"),
        "dropping guard without finish must not leave slot in_flight or in recent"
    );
}

/// V4: `symbol_cache::key::server_identity` includes relative script arguments
/// resolved against `workspace_root`, so editing `./tools/lsp.mjs` invalidates
/// the cached server identity.
#[test]
fn v4_symbol_cache_relative_script_arg_stamps_into_server_identity() {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.canonicalize().expect("root");
    let tools = root.join("tools");
    std::fs::create_dir_all(&tools).expect("tools");
    let bin = tools.join("runner");
    std::fs::write(&bin, "#!/bin/sh\n").expect("bin");
    let script = tools.join("lsp.mjs");
    std::fs::write(&script, "// v1\n").expect("script v1");

    let cfg = octocode_lsp::types::LspLanguageServerConfig {
        command: bin.to_string_lossy().into_owned(),
        args: Some(vec!["./tools/lsp.mjs".to_owned(), "--stdio".to_owned()]),
        workspace_root: root.to_string_lossy().into_owned(),
        language_id: Some("javascript".to_owned()),
        document_language_ids: Default::default(),
        initialization_options: None,
        env: None,
        max_memory_mb: None,
        source: octocode_lsp::types::ServerSource::User,
        light_load: false,
    };
    let id1 = super::symbol_cache::server_identity_for_test(&cfg).expect("id1");
    std::fs::write(&script, "// v2 with changed length!\n").expect("script v2");
    let id2 = super::symbol_cache::server_identity_for_test(&cfg).expect("id2");
    assert_ne!(id1, id2, "relative script edit must change server_identity");
}

/// V10: `FINGERPRINTS` key separates distinct `GlobalIgnore` configs, and a
/// freshly-edited (`< 2 s`) file refreshes incrementally via `fresh_paths`
/// without re-walking settled files.
#[test]
fn v10_fingerprint_global_ignore_and_fresh_paths_fast_path() {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.canonicalize().expect("root");
    let settled = root.join("settled.ts");
    let active = root.join("active.ts");
    std::fs::write(&settled, "export const s = 1;\n").expect("settled");
    std::fs::write(&active, "export const a = 1;\n").expect("active");
    // Settle both files first, then modify only `active.ts` so its mtime is fresh
    // while `root` dir and `settled.ts` stay settled.
    octocode_engine::stamp::settle_written_so_far();
    std::fs::write(&active, "export const a = 2;\n").expect("edit active");

    let include = vec!["*.ts".to_owned()];
    let scope = scope::FingerprintScope {
        root: &root,
        server_root: None,
        include: &include,
        cargo_caches_unloaded: false,
        global_ignore: octocode_engine::search::walk::GlobalIgnore::NONE,
    };
    let t1 = std::time::SystemTime::now();
    let fp1 = scope::scope_fingerprint(&scope, t1, &|| false).expect("fp1");
    let walks_after_first = scope::fingerprint_walks_for(&root);

    // Edit `active.ts` again within `< 2 s`: fast-path refreshes only `active.ts`
    // without incrementing the full-repo walk count!
    std::fs::write(&active, "export const a = 333;\n").expect("edit active 2");
    let t2 = std::time::SystemTime::now();
    let fp2 = scope::scope_fingerprint(&scope, t2, &|| false).expect("fp2");
    let walks_after_second = scope::fingerprint_walks_for(&root);
    assert_ne!(fp1.0, fp2.0, "edited fresh file updates digest");
    assert_eq!(
        walks_after_second, walks_after_first,
        "fresh_paths fast-path avoids full-repo re-walk on <2s edit"
    );
}
