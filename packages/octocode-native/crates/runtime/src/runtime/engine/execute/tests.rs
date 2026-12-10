//! Live `.cache-epoch` synchronization across runtimes sharing `$OCTOCODE_HOME`.
use super::*;
use octocode_github::{ProviderAnswer, SavedAnswer, SavedAnswers};
use octocode_runtime_base::config::{ConfigInput, FileInput, RuntimeSurface};
use octocode_test_support::json_fixture;
use std::collections::BTreeMap;
use std::path::Path;

fn persistent_runtime(home: &Path, workspace: &Path) -> ToolRuntime {
    let local = octocode_runtime_base::config::field::LOCAL_ENABLED
        .env_name()
        .expect("local.enabled has a variable");
    let mut env = BTreeMap::new();
    env.insert(local.to_owned(), "true".to_owned());
    env.insert(
        "OCTOCODE_HOME".to_owned(),
        home.to_string_lossy().into_owned(),
    );
    ToolRuntime::new(ConfigInput {
        env,
        cwd: workspace.to_path_buf(),
        os_home: home.to_path_buf(),
        global_env: FileInput::Missing {
            path: home.join(".env"),
        },
        project_env: FileInput::Missing {
            path: workspace.join(".octocode/.env"),
        },
        config_file: FileInput::Missing {
            path: home.join(".octocoderc"),
        },
        project_config_file: FileInput::Missing {
            path: workspace.join(".octocode/.octocoderc"),
        },
        runtime_surface: RuntimeSurface::Mcp,
    })
    .expect("runtime")
}

#[tokio::test]
async fn sibling_cache_clear_bumps_epoch_and_next_execute_invalidates_warm_ram_state() {
    let root = tempfile::tempdir().expect("tempdir");
    let raw_home = root.path().join("home");
    let raw_workspace = root.path().join("workspace");
    std::fs::create_dir_all(&raw_home).expect("home");
    std::fs::create_dir_all(raw_workspace.join(".git")).expect("git");
    std::fs::create_dir_all(raw_workspace.join("src")).expect("src");
    let home = std::fs::canonicalize(&raw_home).expect("canonical home");
    let workspace = std::fs::canonicalize(&raw_workspace).expect("canonical workspace");
    let src_dir = workspace.join("src");
    std::fs::write(
        src_dir.join("lib.rs"),
        "pub fn unique_epoch_probe_token() -> usize { 7 }\n",
    )
    .expect("write");

    let runtime_a = persistent_runtime(&home, &workspace);
    let runtime_b = persistent_runtime(&home, &workspace);

    // Warm `runtime_a`'s `LocalIndexStore` + `PageReplayMemo` via `localSearch`
    // and its `KeptAnswers` L1/L2 via `provider_answers`.
    let warm_outcome = runtime_a
        .execute(
            runtime_a.admit("warm-search".into()).expect("admit"),
            "localSearch".into(),
            json_fixture(
                r#"{"queries": [{"path": ".", "matchString": ["unique_epoch_probe_token"]}]}"#,
            ),
            Channel::Mcp,
        )
        .await
        .expect("warm localSearch");
    assert!(!warm_outcome.is_error(), "{warm_outcome:?}");

    let scope = "github:public";
    let request = "GET https://api.github.com/repos/octo/demo";
    runtime_a
        .provider_answers
        .as_ref()
        .expect("caching is on")
        .save(
            scope,
            request,
            SavedAnswer {
                answer: ProviderAnswer {
                    request: request.into(),
                    status: 200,
                    headers: vec![("etag".into(), "\"v1\"".into())],
                    body: r#"{"full_name":"octo/demo"}"#.into(),
                    next: None,
                    not_found: None,
                },
                observed_ms: 1_700_000_000_000,
                redirected: false,
            },
        );
    assert!(
        runtime_a
            .provider_answers
            .as_ref()
            .expect("caching is on")
            .load(scope, request)
            .is_some()
    );

    let index_a = runtime_a.local_index.as_ref().expect("local index");
    assert!(
        index_a.has_cached_dir(&src_dir),
        "runtime_a LocalIndexStore must hold warm dir state after localSearch"
    );
    assert_eq!(runtime_a.maintenance.cache_epoch_invalidations(), 0);

    // `runtime_b` runs `cache clear` (bumping `$OCTOCODE_HOME/cache/.cache-epoch`).
    runtime_b
        .clear_caches()
        .await
        .expect("runtime_b clear_caches");
    let bumped_epoch = octocode_runtime_base::cache::read_cache_epoch(&home);
    assert!(bumped_epoch > 0);
    // Before `runtime_a`'s next `execute`, its in-RAM `dir_coords` is still warm.
    assert!(index_a.has_cached_dir(&src_dir));

    // `runtime_a`'s immediate next `execute` (`localFetch`, which does not touch `LocalIndexStore`)
    // observes the bumped `.cache-epoch` and invalidates its warm RAM state.
    let fetch_outcome = runtime_a
        .execute(
            runtime_a.admit("post-clear-fetch".into()).expect("admit"),
            "localFetch".into(),
            json_fixture(r#"{"queries": [{"path": "src/lib.rs"}]}"#),
            Channel::Mcp,
        )
        .await
        .expect("post-clear localFetch");
    assert!(!fetch_outcome.is_error(), "{fetch_outcome:?}");

    assert_eq!(runtime_a.maintenance.cache_epoch_invalidations(), 1);
    assert_eq!(runtime_a.maintenance.observed_cache_epoch(), bumped_epoch);
    assert!(
        !index_a.has_cached_dir(&src_dir),
        "runtime_a LocalIndexStore RAM state must be invalidated on .cache-epoch advance"
    );
    assert!(
        runtime_a
            .provider_answers
            .as_ref()
            .expect("caching is on")
            .load(scope, request)
            .is_none(),
        "runtime_a KeptAnswers must not return cleared answers"
    );

    // Subsequent `execute` without another `cache clear` does not re-invalidate,
    // nor read the unchanged epoch file again.
    let reads = runtime_a.maintenance.cache_epoch_reads();
    let steady_outcome = runtime_a
        .execute(
            runtime_a.admit("steady-fetch".into()).expect("admit"),
            "localFetch".into(),
            json_fixture(r#"{"queries": [{"path": "src/lib.rs"}]}"#),
            Channel::Mcp,
        )
        .await
        .expect("steady localFetch");
    assert!(!steady_outcome.is_error(), "{steady_outcome:?}");
    assert_eq!(runtime_a.maintenance.cache_epoch_invalidations(), 1);
    assert_eq!(runtime_a.maintenance.cache_epoch_reads(), reads);
}
