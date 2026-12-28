use super::*;

#[test]
fn builtin_rust_route_runs_rust_analyzer_headless_by_default() {
    let config =
        default_server_for_file("src/lib.rs", "/workspace", &LspDiscoveryOptions::default())
            .expect("rust route");
    let options = config
        .initialization_options
        .expect("headless rust-analyzer options");
    assert_eq!(
        options.pointer("/cargo/buildScripts/enable"),
        Some(&json!(false))
    );
    assert_eq!(options.pointer("/procMacro/enable"), Some(&json!(false)));
    assert_eq!(options.pointer("/checkOnSave"), Some(&json!(false)));
    assert_eq!(
        options.pointer("/cachePriming"),
        None,
        "cache priming keeps rust-analyzer's default (on)"
    );
    assert_eq!(options.pointer("/cargo/targetDir"), Some(&json!(true)));
    assert_eq!(
        options.pointer("/files/watcher"),
        Some(&json!("client")),
        "file changes must reach the server before a semantic request, including unopened files"
    );
    assert_eq!(
        options.pointer("/workspace/symbol/search/kind"),
        Some(&json!("all_symbols")),
        "a workspaceSymbol of a function name finds functions, not only types"
    );
}

#[test]
fn user_rust_analyzer_options_win_over_headless_defaults() {
    let root = TmpDir::new();
    std::fs::create_dir_all(&root).expect("root");
    let config_path = root.join("lsp-servers.json");
    std::fs::write(
        &config_path,
        r#"{"languageServers":{".rs":{"command":"rust-analyzer","languageId":"rust","initializationOptions":{"procMacro":{"enable":true},"cargo":{"features":"all"}}}}}"#,
    )
    .expect("config");
    let config = default_server_for_file(
        "src/lib.rs",
        &root.to_string_lossy(),
        &LspDiscoveryOptions {
            octocode_home: Some(root.to_path_buf()),
            ..LspDiscoveryOptions::default()
        },
    )
    .expect("user rust route");
    let options = config.initialization_options.expect("options");
    // User keys win…
    assert_eq!(options.pointer("/procMacro/enable"), Some(&json!(true)));
    assert_eq!(options.pointer("/cargo/features"), Some(&json!("all")));
    // …and the defaults fill in everything the user left out.
    assert_eq!(
        options.pointer("/cargo/buildScripts/enable"),
        Some(&json!(false))
    );
    assert_eq!(options.pointer("/checkOnSave"), Some(&json!(false)));
    assert_eq!(
        options.pointer("/cargo/targetDir"),
        Some(&json!(super::super::defaults::rust_analyzer_target_dir(
            &root,
            &root.to_string_lossy()
        )))
    );
}

/// tsgo runs `npm install` for an inferred project unless a
/// `workspace/configuration` section turns its typing acquisition off:
/// `initializationOptions` alone, or typescript-language-server's spelling,
/// leaves it on. The client answers a section from these options.
#[test]
fn tsgo_starts_without_network_typing_acquisition() {
    let mut config = crate::types::LspLanguageServerConfig {
        command: "/opt/bin/tsgo".to_owned(),
        args: None,
        workspace_root: "/w".to_owned(),
        language_id: Some("typescript".to_owned()),
        document_language_ids: Default::default(),
        initialization_options: Some(json!({"js/ts": {"userKey": 1}})),
        env: None,
        max_memory_mb: None,
        source: Default::default(),
        light_load: false,
    };
    crate::config::apply_server_default_options(&mut config, None, None);
    let options = config.initialization_options.expect("options");
    assert_eq!(
        options.pointer("/js~1ts/disableAutomaticTypeAcquisition"),
        Some(&json!(true))
    );
    assert_eq!(options.pointer("/js~1ts/userKey"), Some(&json!(1)));
}

#[test]
fn server_defaults_apply_headless_options_and_are_idempotent() {
    // Unknown server stays untouched.
    let mut unknown = crate::types::LspLanguageServerConfig {
        command: "/opt/bin/custom-unknown-lsp".to_owned(),
        args: None,
        workspace_root: "/w".to_owned(),
        language_id: Some("custom".to_owned()),
        document_language_ids: Default::default(),
        initialization_options: None,
        env: None,
        max_memory_mb: None,
        source: Default::default(),
        light_load: false,
    };
    crate::config::apply_server_default_options(&mut unknown, None, None);
    assert!(unknown.initialization_options.is_none());

    // gopls gets headless defaults + GOMEMLIMIT and is idempotent.
    let mut gopls = crate::types::LspLanguageServerConfig {
        command: "/opt/bin/gopls".to_owned(),
        args: None,
        workspace_root: "/w".to_owned(),
        language_id: Some("go".to_owned()),
        document_language_ids: Default::default(),
        initialization_options: None,
        env: None,
        max_memory_mb: Some(4096),
        source: Default::default(),
        light_load: false,
    };
    crate::config::apply_server_default_options(&mut gopls, None, None);
    let once_gopls = gopls.initialization_options.clone();
    crate::config::apply_server_default_options(&mut gopls, None, None);
    assert_eq!(gopls.initialization_options, once_gopls);
    let gopls_opts = once_gopls.expect("gopls options");
    assert_eq!(gopls_opts.pointer("/staticcheck"), Some(&json!(false)));
    assert_eq!(gopls_opts.pointer("/vulncheck"), Some(&json!("Off")));
    assert_eq!(
        gopls.env.as_ref().and_then(|e| e.get("GOMEMLIMIT")),
        Some(&"3584MiB".to_owned())
    );

    // basedpyright gets openFilesOnly + NODE_OPTIONS heap cap and is idempotent.
    let mut py = crate::types::LspLanguageServerConfig {
        command: "/opt/bin/basedpyright-langserver".to_owned(),
        args: None,
        workspace_root: "/w".to_owned(),
        language_id: Some("python".to_owned()),
        document_language_ids: Default::default(),
        initialization_options: None,
        env: None,
        max_memory_mb: Some(4096),
        source: Default::default(),
        light_load: false,
    };
    crate::config::apply_server_default_options(&mut py, None, None);
    let once_py = py.initialization_options.clone();
    crate::config::apply_server_default_options(&mut py, None, None);
    assert_eq!(py.initialization_options, once_py);
    let py_opts = once_py.expect("basedpyright options");
    assert_eq!(
        py_opts.pointer("/python/analysis/diagnosticMode"),
        Some(&json!("openFilesOnly"))
    );
    assert!(
        py.env
            .as_ref()
            .and_then(|e| e.get("NODE_OPTIONS"))
            .is_some_and(|v| v.contains("--max-old-space-size=3584"))
    );

    // rust-analyzer defaults merge under user keys and are idempotent.
    let mut config = crate::types::LspLanguageServerConfig {
        command: "C:/tools/Rust-Analyzer.exe".to_owned(),
        args: None,
        workspace_root: "/w".to_owned(),
        language_id: Some("rust".to_owned()),
        document_language_ids: Default::default(),
        initialization_options: Some(json!({"checkOnSave": true})),
        env: None,
        max_memory_mb: None,
        source: Default::default(),
        light_load: false,
    };
    crate::config::apply_server_default_options(&mut config, None, None);
    let once = config.initialization_options.clone();
    crate::config::apply_server_default_options(&mut config, None, None);
    assert_eq!(config.initialization_options, once);
    let options = once.expect("options");
    assert_eq!(options.pointer("/checkOnSave"), Some(&json!(true)));
    assert_eq!(options.pointer("/procMacro/enable"), Some(&json!(false)));
}

/// jdtls lists only types in `workspace/symbol` unless it is asked for source
/// method declarations: a method then reads as absent.
#[test]
fn jdtls_workspace_symbols_include_methods() {
    assert_eq!(
        crate::config::defaults::jdtls_headless_options()
            .pointer("/settings/java/symbols/includeSourceMethodDeclarations"),
        Some(&json!(true))
    );
}

/// clangd, jdtls, and Metals start headless and read-only by
/// default, on the built-in route and through `apply_server_default_options`;
/// user args and options still win.
#[test]
fn clangd_jdtls_and_metals_routes_start_headless() {
    let options = LspDiscoveryOptions {
        octocode_home: Some(PathBuf::from("/home/fixture/.octocode")),
        ..LspDiscoveryOptions::default()
    };
    let clangd =
        default_server_for_file("src/main.cpp", "/workspace", &options).expect("clangd route");
    let args = clangd.args.expect("clangd args");
    for flag in crate::config::defaults::CLANGD_HEADLESS_ARGS {
        assert!(args.iter().any(|arg| arg == flag), "{flag} in {args:?}");
    }

    let jdtls =
        default_server_for_file("src/Main.java", "/workspace/java", &options).expect("jdtls route");
    let args = jdtls.args.expect("jdtls args");
    let data = args
        .iter()
        .position(|arg| arg == "-data")
        .and_then(|index| args.get(index + 1))
        .expect("-data <dir>");
    assert!(
        !std::path::Path::new(data).starts_with("/workspace"),
        "jdtls data stays outside the repository: {data}"
    );
    let home = options.octocode_home.clone().expect("octocode home");
    assert_eq!(
        PathBuf::from(data),
        crate::config::defaults::jdtls_data_dir(&home, "/workspace/java")
    );
    assert_ne!(
        crate::config::defaults::jdtls_data_dir(&home, "/workspace/java"),
        crate::config::defaults::jdtls_data_dir(&home, "/workspace/other"),
        "one data dir per workspace"
    );
    let jdtls_options = jdtls.initialization_options.expect("jdtls options");
    assert_eq!(
        jdtls_options.pointer("/settings/java/autobuild/enabled"),
        Some(&json!(false))
    );

    let metals =
        default_server_for_file("build.sbt", "/workspace", &options).expect("metals route");
    let metals_options = metals.initialization_options.expect("metals options");
    assert_eq!(metals_options["isHttpEnabled"], json!(false));
    assert_eq!(metals_options["statusBarProvider"], json!("off"));

    // User values win; defaults fill the rest; re-applying is a no-op.
    let mut config = crate::types::LspLanguageServerConfig {
        command: "/usr/bin/clangd-18".to_owned(),
        args: Some(vec![
            "--background-index".to_owned(),
            "--log=verbose".to_owned(),
        ]),
        workspace_root: "/w".to_owned(),
        language_id: Some("cpp".to_owned()),
        document_language_ids: Default::default(),
        initialization_options: None,
        env: None,
        max_memory_mb: None,
        source: Default::default(),
        light_load: false,
    };
    crate::config::apply_server_default_options(&mut config, None, None);
    let once_args = config.args.clone();
    crate::config::apply_server_default_options(&mut config, None, None);
    assert_eq!(config.args, once_args, "clangd defaults are idempotent");
    let clangd_args = config.args.as_deref().unwrap_or_default();
    assert_eq!(
        &clangd_args[..4],
        [
            "--background-index",
            "--log=verbose",
            "--clang-tidy=false",
            "--pch-storage=disk"
        ]
    );
    assert!(
        clangd_args.get(4).is_some_and(|arg| arg.starts_with("-j=")),
        "clangd adds bounded -j=<n>: {clangd_args:?}"
    );
    config.command = "jdtls".to_owned();
    config.args = Some(vec!["-data".to_owned(), "/mine".to_owned()]);
    config.initialization_options =
        Some(json!({"settings": {"java": {"autobuild": {"enabled": true}}}}));
    crate::config::apply_server_default_options(&mut config, None, None);
    assert_eq!(
        config.args.as_deref().unwrap_or_default(),
        [
            "-data",
            "/mine",
            super::super::defaults::JDTLS_HEADLESS_ARGS[0]
        ]
    );
    // A user's own `--jvm-arg` keeps the default, and re-applying adds nothing.
    let mut own = config.clone();
    own.args = Some(vec!["--jvm-arg=-Xmx1g".to_owned()]);
    crate::config::apply_server_default_options(&mut own, None, None);
    crate::config::apply_server_default_options(&mut own, None, None);
    assert_eq!(
        own.args.as_deref().unwrap_or_default(),
        [
            "--jvm-arg=-Xmx1g",
            super::super::defaults::JDTLS_HEADLESS_ARGS[0]
        ]
    );
    let merged = config.initialization_options.clone().expect("options");
    assert_eq!(
        merged.pointer("/settings/java/autobuild/enabled"),
        Some(&json!(true))
    );
    assert_eq!(
        merged.pointer("/settings/java/import/generatesMetadataFilesAtProjectRoot"),
        Some(&json!(false))
    );
}

/// A built-in server takes the host-derived memory cap; a per-server
/// `maxMemoryMb` in `lsp-servers.json` (0 disables it) is the one
/// override, and `env` of a user entry reaches the server process.
#[test]
fn the_memory_cap_is_host_derived_with_a_per_server_override() {
    let home = TmpDir::new();
    std::fs::create_dir_all(&home).expect("create home");
    std::fs::write(
        home.join("lsp-servers.json"),
        r#"{"languageServers":{".php":{"command":"home-php-server","args":[],"languageId":"php","maxMemoryMb":1500,"env":{"GOMEMLIMIT":"1GiB"}},".lua":{"command":"home-lua-server","args":[],"languageId":"lua","maxMemoryMb":0}}}"#,
    )
    .expect("write user lsp config");
    let options = LspDiscoveryOptions {
        octocode_home: Some(home.to_path_buf()),
        ..LspDiscoveryOptions::default()
    };
    let unset = default_server_for_file("a.go", "/workspace", &options).expect("go");
    assert_eq!(unset.max_memory_mb, None, "unset: the host-derived default");
    let user = default_server_for_file("a.php", "/workspace", &options).expect("php");
    assert_eq!(user.max_memory_mb, Some(1500), "per-server wins");
    // A user entry reports its config file, not where its program lives.
    assert_eq!(user.source, ServerSource::User);
    assert_eq!(
        user.env
            .as_ref()
            .and_then(|env| env.get("GOMEMLIMIT"))
            .map(String::as_str),
        Some("1GiB")
    );
    let disabled = default_server_for_file("a.lua", "/workspace", &options).expect("lua");
    assert_eq!(disabled.max_memory_mb, Some(0), "0 disables the cap");
}

fn capped_server(command: &str, cap: u32) -> LspLanguageServerConfig {
    LspLanguageServerConfig {
        command: command.into(),
        args: None,
        workspace_root: "/workspace".into(),
        language_id: None,
        document_language_ids: Default::default(),
        initialization_options: None,
        env: None,
        max_memory_mb: Some(cap),
        source: Default::default(),
        light_load: false,
    }
}

#[test]
fn derived_runtime_limits_leave_room_under_small_server_caps() {
    for cap in [0, 1, 2, 512, 1024, 1535, 1536, 4096, u32::MAX] {
        let mut ts = capped_server("typescript-language-server", cap);
        crate::config::apply_server_default_options(&mut ts, None, None);
        let heap = ts.initialization_options.expect("options")["maxTsServerMemory"].as_u64();
        match cap {
            0 => assert_eq!(heap, None),
            1 => assert_eq!(heap, Some(1)),
            _ => assert!(
                heap.is_some_and(|mb| (1..u64::from(cap)).contains(&mb)),
                "heap {heap:?} must leave headroom under {cap} MiB"
            ),
        }
        for (command, key, prefix, unit) in [
            ("tsgo", "GOMEMLIMIT", "", "MiB"),
            ("gopls", "GOMEMLIMIT", "", "MiB"),
            (
                "pyright-langserver",
                "NODE_OPTIONS",
                "--max-old-space-size=",
                "",
            ),
        ] {
            let setting = heap.map(|mb| format!("{prefix}{mb}{unit}"));
            let mut config = capped_server(command, cap);
            crate::config::apply_server_default_options(&mut config, None, None);
            assert_eq!(
                config.env.as_ref().and_then(|env| env.get(key)),
                setting.as_ref(),
                "{command}"
            );
            let chosen = format!("{prefix}64{unit}");
            config.env = Some([(key.to_owned(), chosen.clone())].into());
            crate::config::apply_server_default_options(&mut config, None, None);
            assert_eq!(config.env.expect("explicit setting")[key], chosen);
        }
    }
}

/// typescript-language-server runs headless: no network typings, one
/// process, a V8 heap that stays under the cap, and no package.json
/// import scan. Options the user set win.
#[test]
fn typescript_server_gets_headless_options_sized_to_the_cap() {
    let capped = |cap| {
        let mut config = capped_server("typescript-language-server", cap);
        crate::config::apply_server_default_options(&mut config, None, None);
        config
    };
    let ts = crate::config::catalog::default_server_for_file_from(
        "a.ts",
        "/workspace",
        &LspDiscoveryOptions::default(),
        None,
    )
    .expect("ts");
    assert!(ts.initialization_options.is_some(), "headless defaults");
    let init = capped(8192).initialization_options.expect("init options");
    assert_eq!(init["disableAutomaticTypingAcquisition"], true, "{init}");
    assert_eq!(init["tsserver"]["useSyntaxServer"], "never", "{init}");
    assert_eq!(init["maxTsServerMemory"], 8192 - 512, "{init}");
    assert_eq!(
        init["preferences"]["includePackageJsonAutoImports"], "off",
        "{init}"
    );
    // No cap, no heap bound.
    assert!(capped(0).initialization_options.expect("init")["maxTsServerMemory"].is_null());
    // A user value wins.
    let mut config = crate::types::LspLanguageServerConfig {
        initialization_options: Some(json!({"maxTsServerMemory": 1234})),
        ..capped_server("typescript-language-server", 8192)
    };
    crate::config::apply_server_default_options(&mut config, None, None);
    let init = config.initialization_options.expect("init");
    assert_eq!(init["maxTsServerMemory"], 1234, "{init}");
}

/// The default cap follows host memory: a quarter of it, within
/// 4 GiB..8 GiB, never over half of it; an unreadable host keeps the floor.
#[test]
fn the_default_cap_is_a_quarter_of_host_memory_within_bounds() {
    use crate::spawn_limits::default_memory_cap_mb;
    assert_eq!(default_memory_cap_mb(None), 4_096);
    assert_eq!(default_memory_cap_mb(Some(2_048)), 1_024);
    assert_eq!(default_memory_cap_mb(Some(8_192)), 4_096);
    assert_eq!(default_memory_cap_mb(Some(20_000)), 5_000);
    assert_eq!(default_memory_cap_mb(Some(32_768)), 8_192);
    assert_eq!(default_memory_cap_mb(Some(262_144)), 8_192);
}
