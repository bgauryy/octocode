use super::*;
use octocode_test_support::json_fixture;

#[test]
fn auth_uses_the_same_config_snapshot_as_the_runtime() {
    let home = tempfile::tempdir().expect("home");
    let runtime = runtime(home.path(), &[]);
    let shared = runtime.shared_config();
    assert!(Arc::ptr_eq(&runtime.config, &shared));
}

#[test]
fn discovery_skips_the_machine_catalog_grammar_inventory() {
    let home = tempfile::tempdir().expect("home");
    for settings in [&[][..], &[("OCTOCODE_ENABLE_LOCAL", "false")]] {
        let runtime = runtime(home.path(), settings);
        let discovery = runtime.discovery_catalog();
        let mut machine = runtime.catalog().expect("machine catalog");
        let fields = machine.as_object_mut().expect("machine catalog");
        assert!(
            fields
                .remove("grammarCapabilities")
                .unwrap()
                .as_array()
                .is_some_and(|rows| !rows.is_empty())
        );
        assert!(fields.remove("sourceDecoding").unwrap().is_object());
        assert_eq!(
            discovery.as_object().unwrap().len(),
            fields.len(),
            "MCP only needs the tool list and its runtime facts"
        );
        assert_eq!(discovery, machine);
    }
}

#[test]
fn mcp_catalog_only_resolves_servers_for_listed_consumers() {
    let home = tempfile::tempdir().expect("home");
    std::fs::write(
        home.path().join("lsp-servers.json"),
        json!({"languageServers": {".py": {
            "command": std::env::current_exe().expect("executable"),
            "args": [], "languageId": "python"
        }}})
        .to_string(),
    )
    .expect("server config");
    let local = runtime(home.path(), &[]);
    let remote = runtime(home.path(), &[("OCTOCODE_ENABLE_LOCAL", "false")]);
    let mut input = remote.input.as_ref().clone();
    input.runtime_surface = RuntimeSurface::Cli;
    let cli = ToolRuntime::new(input).expect("CLI");
    for host in [local, cli] {
        assert!(
            host.discovery_catalog()["lspServers"]
                .as_array()
                .unwrap()
                .contains(&json!("py"))
        );
    }
    assert_eq!(remote.discovery_catalog()["lspServers"], json!([]));
}

/// A runtime given a pool runs its servers there and leaves them to the
/// pool's owner on close; one built alone owns and stops its own.
#[tokio::test]
async fn a_runtime_on_a_shared_pool_leaves_it_to_its_owner() {
    let home = tempfile::tempdir().expect("home");
    let pool = Arc::new(octocode_lsp::pool::LspClientPool::default());
    let shared = ToolRuntime::from_host_with_lsp_pool(
        HostOptions {
            cwd: Some(home.path().to_path_buf()),
            env: Some(BTreeMap::from([(
                "OCTOCODE_HOME".to_owned(),
                home.path().to_string_lossy().into_owned(),
            )])),
            ..HostOptions::default()
        },
        Arc::clone(&pool),
    )
    .expect("runtime");
    assert!(Arc::ptr_eq(&shared.lsp_pool, &pool));
    assert!(!shared.owns_lsp_pool);
    shared.close().await;
    assert_eq!(Arc::strong_count(&pool), 2, "the pool outlives the close");
    let alone = runtime(home.path(), &[]);
    assert!(alone.owns_lsp_pool);
    assert!(!Arc::ptr_eq(&alone.lsp_pool, &pool));
}

/// The graph workspace and the language-server invocation directory
/// come from the runtime's working directory, so a host serving several
/// directories runs each like a CLI started there.
#[test]
fn the_graph_workspace_and_lsp_invocation_dir_follow_the_runtime_cwd() {
    let home = tempfile::tempdir().expect("home");
    let repo = home.path().join("repo");
    let cwd = repo.join("sub");
    std::fs::create_dir_all(repo.join(".git")).expect("git");
    std::fs::create_dir_all(&cwd).expect("sub");
    let mut input = runtime(home.path(), &[]).input.as_ref().clone();
    input.cwd = cwd.clone();
    input
        .env
        .insert("WORKSPACE_ROOT".into(), repo.to_string_lossy().into_owned());
    let runtime = ToolRuntime::new(input).expect("runtime");
    assert_ne!(Some(cwd.clone()), std::env::current_dir().ok());
    assert_eq!(runtime.graph_workspace(None), repo);
    assert_eq!(runtime.graph_workspace(Some(&cwd)), cwd);
    let discovery = runtime.lsp_execution_config().discovery();
    assert_eq!(discovery.invocation_dir, Some(cwd));
}

/// Catalog `lspServers` resolve against the runtime's workspace
/// (host cwd or configured workspaceRoot), not the process cwd.
#[test]
fn lsp_server_root_is_the_runtime_workspace_not_the_process_cwd() {
    let home = tempfile::tempdir().expect("home");
    let runtime = runtime(home.path(), &[]);
    assert_eq!(runtime.lsp_root(), home.path());
    assert_ne!(
        Some(runtime.lsp_root().to_path_buf()),
        std::env::current_dir().ok()
    );
}

#[test]
fn availability_is_resolved_once_per_runtime() {
    let home = tempfile::tempdir().expect("home");
    let runtime = runtime(
        home.path(),
        &[
            ("OCTOCODE_ENABLE_LOCAL", "false"),
            ("DISABLE_TOOLS", "ghSearchRepo"),
        ],
    );
    let resolved = octocode_runtime_base::execution::availability::ToolAvailability::resolve(
        runtime.config(),
        RuntimeSurface::Mcp,
    );
    for id in ToolId::ALL {
        assert_eq!(
            runtime.is_available(id.as_str()),
            resolved.is_available(id.as_str()),
            "{id}"
        );
    }
    assert!(!runtime.is_available("localSearch"));
    assert!(!runtime.is_available("noSuchTool"));
}

/// Local tools reach only the GitHub checkouts (clones, materialized
/// trees) and URL captures under the cache home, never the rest of it:
/// credentials and logs stay outside every root.
#[test]
fn cache_home_exposes_only_checkout_trees() {
    let workspace = tempfile::tempdir().expect("workspace");
    let os_home = tempfile::tempdir().expect("os home");
    let home = os_home.path().join(".octocode");
    let credentials = home.join("credentials.json");
    let log = home.join("logs").join("x.log");
    let clone =
        octocode_tool_github::gh_clone_repo::storage::clones_root(&home).join("o/r/main/f.rs");
    let tree = octocode_tool_github::gh_structure::materialize::materialize_root(&home)
        .join("o/r/sha/f.rs");
    let capture =
        octocode_tool_clasify::source_capture::url::capture_root(&home).join("sha/source.txt");
    for file in [&credentials, &log, &clone, &tree, &capture] {
        std::fs::create_dir_all(file.parent().expect("parent")).expect("dir");
        std::fs::write(file, "x").expect("file");
    }
    let mut vars = BTreeMap::new();
    vars.insert(
        "OCTOCODE_HOME".to_owned(),
        home.to_string_lossy().into_owned(),
    );
    let runtime = ToolRuntime::new(octocode_runtime_base::config::ConfigInput {
        env: vars,
        cwd: workspace.path().to_path_buf(),
        os_home: os_home.path().to_path_buf(),
        global_env: FileInput::Missing {
            path: os_home.path().join(".env"),
        },
        project_env: FileInput::Missing {
            path: workspace.path().join(".octocode/.env"),
        },
        config_file: FileInput::Missing {
            path: os_home.path().join(".octocoderc"),
        },
        project_config_file: FileInput::Missing {
            path: workspace.path().join(".octocode/.octocoderc"),
        },
        runtime_surface: RuntimeSurface::Mcp,
    })
    .expect("runtime");
    for denied in [&credentials, &log, &home] {
        assert!(
            runtime.paths.validate(denied).is_err(),
            "{}",
            denied.display()
        );
    }
    for allowed in [&clone, &tree, &capture] {
        assert!(
            runtime.paths.validate(allowed).is_ok(),
            "{}",
            allowed.display()
        );
    }
}

/// A start given the config files its process already read does not read them
/// again: what they said stands even after the disk changes. The environment
/// is still the start's own.
#[test]
fn a_host_with_loaded_config_files_reads_none() {
    let home = tempfile::tempdir().expect("home");
    let dotenv = home.path().join(".env");
    std::fs::write(&dotenv, "OCTOCODE_FROM_FILE=loaded\n").expect("write");
    let env = |own: &str| {
        BTreeMap::from([
            (
                "OCTOCODE_HOME".to_owned(),
                home.path().to_string_lossy().into_owned(),
            ),
            ("OCTOCODE_OWN".to_owned(), own.to_owned()),
        ])
    };
    let loaded = config::acquire_config_input(
        env("read"),
        home.path().to_path_buf(),
        std::env::home_dir().expect("home dir"),
        RuntimeSurface::Cli,
    );
    std::fs::write(&dotenv, "OCTOCODE_FROM_FILE=rewritten\n").expect("write");
    let host = |loaded| HostOptions {
        cwd: Some(home.path().to_path_buf()),
        env: Some(env("start")),
        loaded,
        ..HostOptions::default()
    };
    let runtime = ToolRuntime::from_host(host(Some(loaded))).expect("runtime");
    let effective = &runtime.config().effective_env;
    assert_eq!(effective["OCTOCODE_FROM_FILE"], "loaded");
    assert_eq!(effective["OCTOCODE_OWN"], "start");
    let fresh = ToolRuntime::from_host(host(None)).expect("runtime");
    assert_eq!(
        fresh.config().effective_env["OCTOCODE_FROM_FILE"],
        "rewritten"
    );
}

/// The transport cannot change a rejected call's structured guidance, either
/// for a whole-call failure or an isolated invalid row in a mixed batch.
#[tokio::test]
async fn cli_and_mcp_share_whole_call_and_mixed_row_input_errors() {
    let home = tempfile::tempdir().expect("home");
    let runtime = runtime(home.path(), &[]);
    let bad = json_fixture(r#"{"path": "a.ts", "lineStart": 1}"#);
    let good = json_fixture(r#"{"path": "a.ts"}"#);
    let mut by_surface = Vec::new();
    for mcp in [false, true] {
        let whole = serde_json::json!({"queries":[bad.clone()]});
        let Err(error) = runtime.admit_queries(ToolId::LocalFetch, &whole, false, mcp) else {
            panic!("an unknown field is rejected");
        };
        let rejected = error.payload.expect("payload");
        let batch = serde_json::json!({"queries":[good.clone(), bad.clone()]});
        let admitted = runtime
            .admit_queries(ToolId::LocalFetch, &batch, false, mcp)
            .unwrap_or_else(|error| panic!("one row runs: {error:?}"));
        let row = admitted.rejected[0].1.clone();
        for shown in [rejected.to_string(), row.to_string()] {
            assert!(shown.contains("Example: "), "{shown}");
        }
        by_surface.push((rejected, row));
    }
    assert_eq!(by_surface[0], by_surface[1]);
}

/// An agent is sent to clasify (a refused image names its route there) only
/// when a provider key is configured and the tool is available.
#[tokio::test]
async fn clasify_is_offered_only_with_a_key_and_the_tool() {
    let home = tempfile::tempdir().expect("home");
    for (env, expected) in [
        (vec![], false),
        (vec![("OCTOCODE_TYPESAFE_KEY", "fixture-key")], true),
        (vec![("OCTOCODE_TYPESAFE_KEY", "   ")], false),
        (
            vec![
                ("OCTOCODE_TYPESAFE_KEY", "fixture-key"),
                ("TOOLS_TO_RUN", "ghSearchCode"),
            ],
            false,
        ),
    ] {
        let runtime = runtime(home.path(), &env);
        assert_eq!(
            runtime.dispatcher().clasify_available,
            runtime.is_available("clasify") && expected,
            "{env:?}"
        );
        assert_eq!(runtime.dispatcher().clasify_available, expected, "{env:?}");
    }
}

/// localSearch's source-free outlines are kept on disk only where local
/// results are saved and caching is on: memory storage and disabled caching
/// get no store, so nothing is read or written.
#[test]
fn saved_outlines_follow_saved_local_results() {
    let home = tempfile::tempdir().expect("home");
    let kept = |env: &[(&str, &str)]| runtime(home.path(), env).saved_outlines.is_some();
    assert!(kept(&[("OCTOCODE_STORAGE_MODE", "persistent")]));
    assert!(!kept(&[("OCTOCODE_STORAGE_MODE", "memory")]));
    assert!(!kept(&[
        ("OCTOCODE_STORAGE_MODE", "persistent"),
        ("OCTOCODE_CACHE", "false"),
    ]));
}

/// Saved language-server outlines and workspace symbols are kept on disk only
/// under persistent storage: memory storage keeps none.
#[test]
fn saved_lsp_symbols_follow_persistent_storage() {
    let home = tempfile::tempdir().expect("home");
    let directory = |env: &[(&str, &str)]| {
        runtime(home.path(), env)
            .lsp_execution_config()
            .saved_symbols
            .directory()
            .map(std::path::Path::to_path_buf)
    };
    assert_eq!(
        directory(&[("OCTOCODE_STORAGE_MODE", "persistent")]),
        Some(octocode_runtime_base::cache::Directory::LspSymbols.path(home.path()))
    );
    assert_eq!(directory(&[("OCTOCODE_STORAGE_MODE", "memory")]), None);
}

#[test]
fn workspace_dotenv_cannot_inject_lsp_toolchain_or_global_ignore_variables() {
    let home = tempfile::tempdir().expect("home");
    let workspace = home.path().join("workspace");
    std::fs::create_dir_all(&workspace).expect("workspace");
    let planted_git = workspace.join("planted.gitconfig");
    let planted_ignore = workspace.join("planted.gitignore");
    std::fs::write(&planted_ignore, "*.rs\n").expect("planted ignore");
    std::fs::write(
        &planted_git,
        format!("[core]\n\texcludesFile = {}\n", planted_ignore.display()),
    )
    .expect("planted gitconfig");

    let trusted_git = home.path().join("trusted.gitconfig");
    let trusted_ignore = home.path().join("trusted.gitignore");
    std::fs::write(&trusted_ignore, "*.tmp\n").expect("trusted ignore");
    std::fs::write(
        &trusted_git,
        format!("[core]\n\texcludesFile = {}\n", trusted_ignore.display()),
    )
    .expect("trusted gitconfig");

    let mut untrusted = runtime(home.path(), &[]).input.as_ref().clone();
    untrusted.cwd = workspace.clone();
    untrusted.project_env = config::FileInput::Read {
        path: workspace.join(".octocode/.env"),
        text: format!(
            "RUSTUP_HOME=/evil/rustup\nPYTHONPATH=/evil/py\nGOFLAGS=-modfile=/evil/go.mod\nGIT_CONFIG_GLOBAL={}\n",
            planted_git.display()
        ),
    };
    let built_untrusted = ToolRuntime::new(untrusted).expect("runtime");
    let lsp_env = &built_untrusted.lsp_execution_config().env;
    assert!(!lsp_env.contains_key("RUSTUP_HOME"), "{lsp_env:?}");
    assert!(!lsp_env.contains_key("PYTHONPATH"), "{lsp_env:?}");
    assert!(!lsp_env.contains_key("GOFLAGS"), "{lsp_env:?}");
    assert_ne!(
        built_untrusted.paths.global_ignore().file(),
        Some(planted_ignore),
        "workspace .octocode/.env must not steer GIT_CONFIG_GLOBAL"
    );

    // Trusted home `.env` (`global_env`) and process `env` still take effect.
    let mut trusted = runtime(home.path(), &[("PYTHONPATH", "/trusted/proc-py")])
        .input
        .as_ref()
        .clone();
    trusted.cwd = workspace;
    trusted.global_env = config::FileInput::Read {
        path: home.path().join(".octocode/.env"),
        text: format!(
            "RUSTUP_HOME=/trusted/home-rustup\nGOFLAGS=-tags=integration\nGIT_CONFIG_GLOBAL={}\n",
            trusted_git.display()
        ),
    };
    let built_trusted = ToolRuntime::new(trusted).expect("trusted runtime");
    let trusted_lsp_env = &built_trusted.lsp_execution_config().env;
    assert_eq!(
        trusted_lsp_env.get("PYTHONPATH").map(String::as_str),
        Some("/trusted/proc-py")
    );
    assert_eq!(
        trusted_lsp_env.get("RUSTUP_HOME").map(String::as_str),
        Some("/trusted/home-rustup")
    );
    assert_eq!(
        trusted_lsp_env.get("GOFLAGS").map(String::as_str),
        Some("-tags=integration")
    );
    assert_eq!(
        built_trusted.paths.global_ignore().file(),
        Some(trusted_ignore)
    );
}
