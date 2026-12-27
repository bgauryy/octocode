use super::*;

fn entry(extra: &str) -> String {
    format!(r#"{{"command":"clangd","languageId":"c"{extra}}}"#)
}

#[test]
fn a_wrong_entry_costs_only_itself() {
    let content = format!(
        r#"{{"languageServers":{{".c":{},".py":{{"command":"x"}},"go":{}}}}}"#,
        entry(""),
        entry("")
    );
    let parsed = parse_user_config(&content);
    assert_eq!(parsed.servers.keys().collect::<Vec<_>>(), [".c"]);
    let on = |key: &str| {
        parsed
            .problems
            .iter()
            .filter(|(entry, _)| entry.as_deref() == Some(key))
            .count()
    };
    assert_eq!((on(".py"), on("go")), (1, 1));
}

#[test]
fn a_whole_file_problem_says_where_and_routes_nothing() {
    let parsed = parse_user_config("{\n  \"languageServers\": {,}\n}");
    assert!(parsed.servers.is_empty());
    assert!(
        parsed.problems[0].1.contains("line 2"),
        "{:?}",
        parsed.problems
    );
    let parsed = parse_user_config(r#"{"servers":{}}"#);
    assert!(parsed.problems[0].1.contains("languageServers"));
}

#[test]
fn unknown_fields_are_reported_and_keep_the_entry() {
    let content = format!(
        r#"{{"languageServers":{{".c":{}}}}}"#,
        entry(r#","arg":["--x"]"#)
    );
    let parsed = parse_user_config(&content);
    assert!(parsed.servers.contains_key(".c"));
    assert!(parsed.problems[0].1.contains("`arg`"));
}

#[test]
fn a_rejected_launch_is_reported_not_silently_replaced() {
    let content =
        r#"{"languageServers":{".c":{"command":"bash","args":["-c","x"],"languageId":"c"}}}"#;
    let parsed = parse_user_config(content);
    assert!(parsed.servers.is_empty());
    assert!(parsed.problems[0].1.contains("shell"));
}

#[test]
fn problems_never_echo_values() {
    let secret = "s3cr3t-token-value";
    let content = format!(
        r#"{{"languageServers":{{".c":{{"command":"clangd","languageId":"c","env":{{"K":7}},"maxMemoryMb":"{secret}"}}}}}}"#
    );
    let parsed = parse_user_config(&content);
    assert!(!format!("{:?}", parsed.problems).contains(secret));
    assert!(!parsed.problems.is_empty());
}

#[test]
fn problems_reach_only_the_extensions_they_change() {
    let home = tempfile::tempdir().expect("home");
    std::fs::write(
        home.path().join("lsp-servers.json"),
        r#"{"languageServers":{".c":{"command":"x"}}}"#,
    )
    .expect("config");
    let options = LspDiscoveryOptions {
        octocode_home: Some(home.path().to_path_buf()),
        ..LspDiscoveryOptions::default()
    };
    assert_eq!(user_config_problems_for(".c", "/w", &options).len(), 1);
    // A header routes with its language family.
    assert_eq!(user_config_problems_for(".h", "/w", &options).len(), 1);
    assert!(user_config_problems_for(".py", "/w", &options).is_empty());
}

/// One entry routes its language's other spellings to the same server.
#[test]
fn an_entry_routes_its_language_family() {
    for (entry, sibling) in [
        (".c", ".h"),
        (".c", ".cpp"),
        (".cpp", ".hpp"),
        (".cu", ".h"),
        (".py", ".pyi"),
        (".scala", ".sbt"),
        (".ts", ".mts"),
        (".js", ".jsx"),
    ] {
        assert!(
            family_siblings(sibling).contains(&entry),
            "{entry} {sibling}"
        );
    }
    assert!(!family_siblings(".py").contains(&".ts"));
    assert!(family_siblings(".go").is_empty());
}

#[test]
fn document_language_ids_follow_only_the_selected_custom_launch() {
    let home = tempfile::tempdir().expect("home");
    std::fs::write(
        home.path().join("lsp-servers.json"),
        r#"{"languageServers":{
            ".ts":{"command":"custom-server","languageId":"typescript"},
            ".tsx":{"command":"custom-server","languageId":"typescriptreact"},
            ".js":{"command":"custom-server","args":["--other"],"languageId":"custom-js"},
            ".h":{"command":"other-server","languageId":"cpp"}
        }}"#,
    )
    .expect("config");
    let options = LspDiscoveryOptions {
        octocode_home: Some(home.path().to_path_buf()),
        ..Default::default()
    };
    let root = home.path().to_string_lossy();
    let expected = std::collections::BTreeMap::from([
        (".ts".to_owned(), "typescript".to_owned()),
        (".tsx".to_owned(), "typescriptreact".to_owned()),
    ]);
    for extension in [".ts", ".tsx", ".mts"] {
        let routed = user_server_for_extension(extension, &root, &options).expect("route");
        assert_eq!(routed.config.document_language_ids, expected, "{extension}");
    }
    let other = user_server_for_extension(".js", &root, &options).expect("other route");
    assert_eq!(
        other.config.document_language_ids,
        std::collections::BTreeMap::from([(".js".to_owned(), "custom-js".to_owned())])
    );
}

#[test]
fn document_language_ids_keep_project_configuration_precedence() {
    let home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    std::fs::create_dir_all(project.path().join(".octocode")).expect("config directory");
    std::fs::write(
        home.path().join("lsp-servers.json"),
        r#"{"languageServers":{
            ".js":{"command":"custom-server","languageId":"home-js"},
            ".jsx":{"command":"custom-server","languageId":"home-jsx"}
        }}"#,
    )
    .expect("home config");
    std::fs::write(
        project.path().join(PROJECT_CONFIG),
        r#"{"languageServers":{
            ".js":{"command":"custom-server","languageId":"project-js"}
        }}"#,
    )
    .expect("project config");
    let options = LspDiscoveryOptions {
        trust_project_config: true,
        octocode_home: Some(home.path().to_path_buf()),
        ..Default::default()
    };
    let routed = user_server_for_extension(".jsx", &project.path().to_string_lossy(), &options)
        .expect("project sibling route");
    assert_eq!(
        routed.config.language_id.as_deref(),
        Some("javascriptreact")
    );
    assert_eq!(
        routed.config.document_language_ids,
        std::collections::BTreeMap::from([(".js".to_owned(), "project-js".to_owned())])
    );
}

#[test]
fn a_project_file_nothing_trusts_is_reported_ignored() {
    let root = tempfile::tempdir().expect("root");
    std::fs::create_dir_all(root.path().join(".octocode")).expect("dir");
    std::fs::write(root.path().join(PROJECT_CONFIG), "{}").expect("config");
    let root = root.path().to_string_lossy().into_owned();
    let reports = user_config_reports(&root, &LspDiscoveryOptions::default());
    assert_eq!(reports.len(), 1);
    assert_eq!(
        (reports[0].source, reports[0].state),
        ("project", "ignored")
    );
    let trusted = LspDiscoveryOptions {
        trust_project_config: true,
        ..LspDiscoveryOptions::default()
    };
    assert_eq!(user_config_reports(&root, &trusted)[0].state, "read");
}

/// A Swift package outside any repository: `Package.swift` two levels above
/// the source. The built-in rules know no Swift marker and root the file's own
/// directory; the entry's `rootMarkers` root the package.
#[test]
fn root_markers_of_the_routing_entry_root_the_package() {
    let home = tempfile::tempdir().expect("home");
    let package = tempfile::tempdir().expect("package");
    let sources = package.path().join("Sources").join("P");
    std::fs::create_dir_all(&sources).expect("sources");
    std::fs::write(
        package.path().join("Package.swift"),
        "// swift-tools-version:5.9\n",
    )
    .expect("manifest");
    let file = sources.join("lib.swift");
    std::fs::write(&file, "public func f() {}\n").expect("source");
    let file = file.to_string_lossy().into_owned();
    let options = LspDiscoveryOptions {
        octocode_home: Some(home.path().to_path_buf()),
        ..Default::default()
    };
    let config = |entry: &str| {
        std::fs::write(
            home.path().join("lsp-servers.json"),
            format!(r#"{{"languageServers":{{".swift":{entry}}}}}"#),
        )
        .expect("config");
    };
    let built_in =
        crate::workspace::resolve_workspace_root_for_file(file.clone()).expect("built-in root");
    if built_in != sources.to_string_lossy() {
        return; // an ancestor of the temp dir holds a project marker
    }
    config(r#"{"command":"sourcekit-lsp","languageId":"swift"}"#);
    assert_eq!(
        workspace_root_for_file(&file, &options).expect("root"),
        built_in
    );
    config(r#"{"command":"sourcekit-lsp","languageId":"swift","rootMarkers":["Package.swift"]}"#);
    assert_eq!(
        workspace_root_for_file(&file, &options).expect("root"),
        package.path().to_string_lossy()
    );
    // A marker nothing holds leaves the built-in root.
    config(r#"{"command":"sourcekit-lsp","languageId":"swift","rootMarkers":["Nothing.here"]}"#);
    assert_eq!(
        workspace_root_for_file(&file, &options).expect("root"),
        built_in
    );
}

/// Inside a repository the search stops at its root: a marker above it belongs
/// to something else.
#[test]
fn root_markers_stay_in_the_repository() {
    let home = tempfile::tempdir().expect("home");
    let outer = tempfile::tempdir().expect("outer");
    std::fs::write(outer.path().join("Package.swift"), "").expect("outer manifest");
    let repo = outer.path().join("repo");
    let sources = repo.join("Sources");
    std::fs::create_dir_all(repo.join(".git")).expect("git");
    std::fs::create_dir_all(&sources).expect("sources");
    let file = sources.join("lib.swift").to_string_lossy().into_owned();
    std::fs::write(&file, "").expect("source");
    std::fs::write(
        home.path().join("lsp-servers.json"),
        r#"{"languageServers":{".swift":{"command":"sourcekit-lsp","languageId":"swift","rootMarkers":["Package.swift"]}}}"#,
    )
    .expect("config");
    let options = LspDiscoveryOptions {
        octocode_home: Some(home.path().to_path_buf()),
        ..Default::default()
    };
    assert_eq!(
        workspace_root_for_file(&file, &options).expect("root"),
        repo.to_string_lossy()
    );
}

#[test]
fn a_root_marker_that_climbs_or_is_absolute_costs_the_entry() {
    for markers in [
        r#"["../x"]"#,
        r#"["/abs"]"#,
        r#"[""]"#,
        r#""Package.swift""#,
    ] {
        let content = format!(
            r#"{{"languageServers":{{".c":{}}}}}"#,
            entry(&format!(r#","rootMarkers":{markers}"#))
        );
        let parsed = parse_user_config(&content);
        assert!(parsed.servers.is_empty(), "{markers}");
        assert!(parsed.problems[0].1.contains("rootMarkers"), "{markers}");
    }
}

/// V4: Ancestor `.octocode/lsp-servers.json` survives `rootMarkers` narrowing
/// to a subproject (including glob markers like `*.xcodeproj`), and custom
/// extensions are recognized by `directory_languages_with_options` and
/// `detect_language_id_for_workspace`.
#[test]
fn ancestor_project_config_survives_glob_root_markers_and_directory_discovery() {
    let repo = tempfile::tempdir().expect("repo");
    std::fs::create_dir_all(repo.path().join(".git")).expect("git");
    std::fs::create_dir_all(repo.path().join(".octocode")).expect("octocode");
    std::fs::write(
        repo.path().join(PROJECT_CONFIG),
        r#"{"languageServers":{
            ".swift":{"command":"sourcekit-lsp","languageId":"swift","rootMarkers":["*.xcodeproj"]},
            ".php":{"command":"intelephense","args":["--stdio"],"languageId":"php"}
        }}"#,
    )
    .expect("project config");

    let ios = repo.path().join("ios");
    std::fs::create_dir_all(ios.join("App.xcodeproj")).expect("xcodeproj dir");
    std::fs::create_dir_all(ios.join("Sources")).expect("sources");
    let swift_file = ios.join("Sources").join("App.swift");
    std::fs::write(&swift_file, "public struct App {}\n").expect("swift");
    let php_dir = repo.path().join("web");
    std::fs::create_dir_all(&php_dir).expect("web");
    let php_file = php_dir.join("index.php");
    std::fs::write(&php_file, "<?php function run() {}\n").expect("php");

    let trusted = LspDiscoveryOptions {
        trust_project_config: true,
        ..Default::default()
    };
    let swift_path = swift_file.to_string_lossy().into_owned();
    let narrowed_root = workspace_root_for_file(&swift_path, &trusted).expect("narrowed root");
    assert_eq!(
        std::path::PathBuf::from(&narrowed_root)
            .canonicalize()
            .unwrap_or_else(|_| std::path::PathBuf::from(&narrowed_root)),
        ios.canonicalize().unwrap_or(ios.clone()),
        "glob *.xcodeproj narrows workspace root to subproject"
    );
    let routed = crate::config::default_server_for_file(&swift_path, &narrowed_root, &trusted)
        .expect("ancestor .octocode/lsp-servers.json still routes narrowed subproject");
    assert_eq!(routed.command, "sourcekit-lsp");
    assert_eq!(routed.source, ServerSource::Project);

    // Custom extension discovery in directory helpers and detect_language_id_for_workspace.
    let php_dir_str = php_dir.to_string_lossy().into_owned();
    let repo_str = repo.path().to_string_lossy().into_owned();
    let langs = crate::config::directory_languages_with_options(&php_dir_str, &repo_str, &trusted);
    assert!(langs.iter().any(|ext| ext == ".php"), "{langs:?}");
    let rep =
        crate::config::directory_representative_with_options(&php_dir_str, &repo_str, &trusted);
    assert!(rep.is_some(), "custom .php representative found");
    assert_eq!(
        crate::config::detect_language_id_for_workspace(
            &php_file.to_string_lossy(),
            &repo_str,
            &trusted
        )
        .as_deref(),
        Some("php")
    );
    let dir_server = crate::config::default_server_for_directory(&php_dir_str, &repo_str, &trusted)
        .expect("custom .php directory server");
    assert_eq!(dir_server.command, "intelephense");
}

/// V4: Unified C++ family siblings and stem-matched `is_rust_analyzer_command`.
#[test]
fn cpp_family_siblings_and_rust_analyzer_stem_matching() {
    for ext in [
        ".h", ".hpp", ".hh", ".hxx", ".inl", ".cppm", ".ixx", ".cc", ".cxx", ".cpp", ".c++",
    ] {
        let siblings = family_siblings(ext);
        assert!(
            siblings.contains(&".cpp") && siblings.contains(&".h"),
            "{ext} -> {siblings:?}"
        );
    }
    assert!(crate::config::is_rust_analyzer_command("rust-analyzer"));
    assert!(crate::config::is_rust_analyzer_command(
        "/opt/bin/rust-analyzer-1.85"
    ));
    assert!(crate::config::is_rust_analyzer_command(
        "C:\\bin\\Rust-Analyzer.exe"
    ));
    assert!(!crate::config::is_rust_analyzer_command(
        "my-rust-analyzer-wrapper"
    ));
}

/// O12: `load_user_config` memoizes settled configs and ENOENT misses by
/// `symlink_metadata`, and immediately observes file creation and edits.
#[test]
fn user_config_cache_memoizes_missing_and_settled_files_and_invalidates_on_edit() {
    use octocode_engine::stamp::settle_written_so_far;
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("lsp-servers.json");

    // Negative cache on ENOENT.
    assert!(load_user_config(&path).is_none());
    assert!(load_user_config(&path).is_none());

    // Creating the file invalidates the ENOENT cache entry immediately.
    std::fs::write(
        &path,
        r#"{"languageServers":{".zig":{"command":"zls","languageId":"zig"}}}"#,
    )
    .expect("write v1");
    settle_written_so_far();
    let first = load_user_config(&path).expect("loaded v1");
    let second = load_user_config(&path).expect("cached v1");
    assert!(
        Arc::ptr_eq(&first, &second),
        "settled config must reuse the memoized Arc<ParsedConfig>"
    );
    assert_eq!(first.servers[".zig"].command, "zls");

    // Editing the file invalidates the memoized Arc on the next read.
    std::fs::write(
        &path,
        r#"{"languageServers":{".zig":{"command":"zls-next","languageId":"zig"}}}"#,
    )
    .expect("write v2");
    settle_written_so_far();
    let third = load_user_config(&path).expect("loaded v2");
    assert!(!Arc::ptr_eq(&first, &third));
    assert_eq!(third.servers[".zig"].command, "zls-next");

    // Unsettled symlink target must NOT be conflated with a dangling symlink
    // and must bypass + evict any stale cached entry.
    #[cfg(unix)]
    {
        let target = dir.path().join("target-lsp.json");
        let link = dir.path().join("link-lsp.json");
        std::fs::write(
            &target,
            r#"{"languageServers":{".zig":{"command":"zls-v1","languageId":"zig"}}}"#,
        )
        .expect("write target v1");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        settle_written_so_far();
        let sym_v1 = load_user_config(&link).expect("settled symlink v1");
        assert_eq!(sym_v1.servers[".zig"].command, "zls-v1");
        let sym_v1_cached = load_user_config(&link).expect("cached symlink v1");
        assert!(Arc::ptr_eq(&sym_v1, &sym_v1_cached));

        // Write a future-dated (unsettled) update to the symlink target.
        std::fs::write(
            &target,
            r#"{"languageServers":{".zig":{"command":"zls-v2","languageId":"zig"}}}"#,
        )
        .expect("write target v2");
        let future = std::time::SystemTime::now() + std::time::Duration::from_secs(600);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&target)
            .expect("open target")
            .set_times(std::fs::FileTimes::new().set_modified(future))
            .expect("future mtime");
        let sym_v2 = load_user_config(&link).expect("unsettled symlink v2 must be read");
        assert_eq!(sym_v2.servers[".zig"].command, "zls-v2");
        assert!(
            USER_CONFIG_CACHE.get(&link).is_none(),
            "unsettled symlink target must bypass and evict the cache"
        );
    }
}

#[test]
fn plain_directory_below_home_does_not_treat_home_octocode_as_project_config() {
    let fake_home = tempfile::tempdir().expect("fake home");
    let home_octocode = fake_home.path().join(".octocode");
    std::fs::create_dir_all(&home_octocode).expect("home .octocode");
    std::fs::write(
        home_octocode.join("lsp-servers.json"),
        r#"{"languageServers":{".ts":{"command":"home-ts-lsp","languageId":"typescript"}}}"#,
    )
    .expect("home config");

    let scratch = fake_home.path().join("scratch").join("plain-project");
    std::fs::create_dir_all(&scratch).expect("scratch");
    let scratch_str = scratch.to_string_lossy().into_owned();

    // Untrusted options with no octocode_home: only the plain directory's own
    // missing `.octocode/lsp-servers.json` is reported, not `fake_home/.octocode`.
    let untrusted = LspDiscoveryOptions::default();
    let reports = user_config_reports(&scratch_str, &untrusted);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(reports[0].state, "missing");

    // Trusted project options with octocode_home = None: `fake_home/.octocode`
    // above a non-git directory is never consulted as a project config.
    let trusted_project_only = LspDiscoveryOptions {
        trust_project_config: true,
        octocode_home: None,
        ..Default::default()
    };
    assert!(
        user_server_for_extension(".ts", &scratch_str, &trusted_project_only).is_none(),
        "ancestor ~/.octocode outside git must not act as project config"
    );
}
