use super::*;
use crate::config::defaults::runtime_limit_mb;

/// A trusted workspace's native TypeScript server is preferred over
/// tsserver; an untrusted one never swaps in a checkout's executable.
#[cfg(unix)]
#[test]
fn a_trusted_workspace_tsgo_is_preferred_over_tsserver() {
    use std::os::unix::fs::PermissionsExt;
    let root = TmpDir::new();
    let bin = root.join("node_modules").join(".bin");
    std::fs::create_dir_all(&bin).expect("bin dir");
    let tsgo = bin.join("tsgo");
    std::fs::write(&tsgo, "#!/bin/sh\n").expect("tsgo");
    std::fs::set_permissions(&tsgo, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let Some(root_str) = root.to_str() else {
        panic!("temporary root is not utf-8");
    };
    let trusted = LspDiscoveryOptions {
        trust_project_config: true,
        ..LspDiscoveryOptions::default()
    };
    let config =
        crate::config::catalog::default_server_for_file_from("a.ts", root_str, &trusted, None)
            .expect("ts");
    assert_eq!(PathBuf::from(&config.command), tsgo);
    assert_eq!(
        config.args.as_deref(),
        Some(&["--lsp".to_owned(), "-stdio".to_owned()][..])
    );
    // tsgo is a Go program: its GC works toward the derived GOMEMLIMIT
    // unless the user's `env` already chose one.
    let cap = crate::spawn_limits::effective_memory_cap_mb(config.max_memory_mb)
        .expect("the default cap is on");
    assert_eq!(
        config.env.as_ref().and_then(|env| env.get("GOMEMLIMIT")),
        Some(&format!("{}MiB", runtime_limit_mb(cap))),
        "{config:?}"
    );
    // tsgo drops constructor functions and `this` expandos, so JavaScript
    // stays on tsserver; every TypeScript extension takes the native one.
    for file in ["a.tsx", "a.mts", "a.cts"] {
        let ts =
            crate::config::catalog::default_server_for_file_from(file, root_str, &trusted, None)
                .expect(file);
        assert_eq!(PathBuf::from(&ts.command), tsgo, "{file}");
    }
    for file in ["a.js", "a.jsx", "a.mjs", "a.cjs"] {
        let js =
            crate::config::catalog::default_server_for_file_from(file, root_str, &trusted, None)
                .expect(file);
        assert_ne!(PathBuf::from(&js.command), tsgo, "{file} stays on tsserver");
    }
    // `None`: an install tree without a bundled tsgo (the checkout that
    // runs these tests ships one beside the test binary); the bundled
    // route has its own tests below.
    let untrusted = crate::config::catalog::default_server_for_file_from(
        "a.ts",
        root_str,
        &LspDiscoveryOptions::default(),
        None,
    )
    .expect("ts");
    assert_ne!(PathBuf::from(&untrusted.command), tsgo);
    assert!(
        format!("{} {:?}", untrusted.command, untrusted.args)
            .contains("typescript-language-server"),
        "{untrusted:?}"
    );
}

/// An install tree whose `node_modules` ships octocode's own tsgo, plus
/// the anchor file (the executable) inside it.
#[cfg(unix)]
fn install_with_bundled_tsgo() -> (TmpDir, PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let install = TmpDir::new();
    let package = install
        .join("node_modules")
        .join("@typescript")
        .join(format!(
            "native-preview-{}",
            crate::managed::npm_platform_id()
        ))
        .join("lib");
    std::fs::create_dir_all(&package).expect("package dir");
    let tsgo = package.join("tsgo");
    std::fs::write(&tsgo, "#!/bin/sh\n").expect("tsgo");
    std::fs::set_permissions(&tsgo, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let anchor = install.join("node_modules/octocode-native/octocode.node");
    std::fs::create_dir_all(anchor.parent().expect("parent")).expect("anchor dir");
    std::fs::write(&anchor, "").expect("anchor");
    let tsgo = std::fs::canonicalize(tsgo).expect("canonical tsgo");
    (install, anchor, tsgo)
}

/// Octocode's own tsgo serves TypeScript whatever the trust state, and
/// a tsgo the scanned checkout ships is never run untrusted.
#[cfg(unix)]
#[test]
fn the_bundled_tsgo_serves_typescript_in_an_untrusted_workspace() {
    use crate::config::catalog::default_server_for_file_from;
    use std::os::unix::fs::PermissionsExt;
    let (_install, anchor, tsgo) = install_with_bundled_tsgo();
    let workspace = TmpDir::new();
    let shipped = workspace.join("node_modules").join(".bin");
    std::fs::create_dir_all(&shipped).expect("bin dir");
    let shipped_tsgo = shipped.join("tsgo");
    std::fs::write(&shipped_tsgo, "#!/bin/sh\n").expect("shipped tsgo");
    std::fs::set_permissions(&shipped_tsgo, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let root = workspace.to_str().expect("utf-8 root");
    let untrusted = LspDiscoveryOptions::default();

    for file in ["a.ts", "a.tsx", "a.mts", "a.cts"] {
        let config =
            default_server_for_file_from(file, root, &untrusted, Some(&anchor)).expect(file);
        assert_eq!(PathBuf::from(&config.command), tsgo, "{file}");
        assert_eq!(config.source, ServerSource::Bundled, "{file}");
        assert_eq!(
            config.args.as_deref(),
            Some(&["--lsp".to_owned(), "-stdio".to_owned()][..])
        );
    }
    // The Go GC works toward GOMEMLIMIT, set under the memory cap.
    let config = default_server_for_file_from("a.ts", root, &untrusted, Some(&anchor)).expect("ts");
    let cap = crate::spawn_limits::effective_memory_cap_mb(config.max_memory_mb)
        .expect("the default cap is on");
    assert_eq!(
        config.env.as_ref().and_then(|env| env.get("GOMEMLIMIT")),
        Some(&format!("{}MiB", runtime_limit_mb(cap))),
        "{config:?}"
    );
    // JavaScript stays on tsserver.
    for file in ["a.js", "a.jsx", "a.mjs", "a.cjs"] {
        let js = default_server_for_file_from(file, root, &untrusted, Some(&anchor)).expect(file);
        assert_ne!(PathBuf::from(&js.command), tsgo, "{file}");
    }
}

/// A trusted workspace's own tsgo (its TypeScript version) still wins
/// over octocode's bundled one.
#[cfg(unix)]
#[test]
fn a_trusted_workspace_tsgo_wins_over_the_bundled_one() {
    use crate::config::catalog::default_server_for_file_from;
    use std::os::unix::fs::PermissionsExt;
    let (_install, anchor, bundled) = install_with_bundled_tsgo();
    let workspace = TmpDir::new();
    let shipped = workspace.join("node_modules").join(".bin");
    std::fs::create_dir_all(&shipped).expect("bin dir");
    let shipped_tsgo = shipped.join("tsgo");
    std::fs::write(&shipped_tsgo, "#!/bin/sh\n").expect("shipped tsgo");
    std::fs::set_permissions(&shipped_tsgo, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let root = workspace.to_str().expect("utf-8 root");
    let trusted = LspDiscoveryOptions {
        trust_project_config: true,
        ..LspDiscoveryOptions::default()
    };
    let config = default_server_for_file_from("a.ts", root, &trusted, Some(&anchor)).expect("ts");
    assert_eq!(PathBuf::from(&config.command), shipped_tsgo);
    assert_ne!(PathBuf::from(&config.command), bundled);
}

/// Without a bundled tsgo the route stays tsserver, and the fallback is
/// offered only where a native route exists: a user server entry is the
/// user's explicit choice and has no fallback.
#[cfg(unix)]
#[test]
fn concurrent_servers_are_enabled_while_single_threaded_stay_serial() {
    let config = |command: &str| LspLanguageServerConfig {
        command: command.to_owned(),
        args: None,
        workspace_root: "/workspace".to_owned(),
        language_id: Some("typescript".to_owned()),
        document_language_ids: Default::default(),
        initialization_options: None,
        env: None,
        max_memory_mb: None,
        source: Default::default(),
        light_load: false,
    };
    for cmd in [
        "/i/@typescript/native-preview-darwin-arm64/lib/tsgo",
        "tsgo",
        "rust-analyzer",
        "rust-analyzer-1.85",
        "gopls",
        "clangd",
        "clangd-18",
        "basedpyright-langserver",
        "pyright-langserver",
    ] {
        assert!(
            serves_requests_concurrently(&config(cmd)),
            "{cmd} should serve concurrent reads"
        );
    }
    for cmd in ["typescript-language-server", "pylsp", "custom-lsp"] {
        assert!(
            !serves_requests_concurrently(&config(cmd)),
            "{cmd} should stay serialized"
        );
    }
}

/// tsgo answers `workspace/symbol` with at most 256 symbols
/// (typescript-go `internal/ls/symbols.go`); other servers have no
/// known cap.
#[test]
fn servers_that_cap_workspace_symbols_state_their_limit() {
    let config = |command: &str, args: &[&str], options: Option<serde_json::Value>| {
        LspLanguageServerConfig {
            command: command.to_owned(),
            args: Some(args.iter().map(|arg| (*arg).to_owned()).collect()),
            workspace_root: "/workspace".to_owned(),
            language_id: Some("typescript".to_owned()),
            document_language_ids: Default::default(),
            initialization_options: options,
            env: None,
            max_memory_mb: None,
            source: Default::default(),
            light_load: false,
        }
    };
    let limit = |command: &str| crate::config::workspace_symbol_limit(&config(command, &[], None));
    assert_eq!(
        limit("/i/@typescript/native-preview-darwin-arm64/lib/tsgo"),
        Some(256)
    );
    assert_eq!(limit("tsgo.cmd"), Some(256));
    assert_eq!(limit("typescript-language-server"), None);
    // gopls answers at most `maxSymbols`; rust-analyzer and clangd at their
    // default result limits, until configured otherwise.
    assert_eq!(limit("gopls"), Some(100));
    assert_eq!(limit("rust-analyzer"), Some(128));
    assert_eq!(limit("clangd"), Some(100));
    let ra = |options| {
        crate::config::workspace_symbol_limit(&config("rust-analyzer", &[], Some(options)))
    };
    assert_eq!(
        ra(json!({"workspace": {"symbol": {"search": {"limit": 500}}}})),
        Some(500)
    );
    let clangd =
        |args: &[&str]| crate::config::workspace_symbol_limit(&config("clangd", args, None));
    assert_eq!(clangd(&["--limit-results=40"]), Some(40));
    assert_eq!(clangd(&["--limit-results", "7"]), Some(7));
    assert_eq!(clangd(&["-limit-results=12"]), Some(12), "one dash");
    assert_eq!(
        clangd(&["-limit-results", "9"]),
        Some(9),
        "one dash, two tokens"
    );
    assert_eq!(clangd(&["--limit-results=0"]), None, "0 is no limit");
    assert_eq!(clangd(&["--limit-resultsx=5"]), Some(100), "another flag");
}

#[cfg(unix)]
#[test]
fn tsserver_is_the_fallback_when_tsgo_is_absent_or_fails() {
    use crate::config::{
        catalog::default_server_for_file_from, catalog::typescript_server_fallback_from,
    };
    let (_install, anchor, tsgo) = install_with_bundled_tsgo();
    let bare = TmpDir::new();
    std::fs::create_dir_all(&bare).expect("bare install");
    let bare_anchor = bare.join("octocode-mcp");
    let workspace = TmpDir::new();
    std::fs::create_dir_all(&workspace).expect("workspace");
    let root = workspace.to_str().expect("utf-8 root");
    let options = LspDiscoveryOptions::default();

    let absent = default_server_for_file_from("a.ts", root, &options, Some(&bare_anchor))
        .expect("ts without tsgo");
    assert!(
        format!("{} {:?}", absent.command, absent.args).contains("typescript-language-server"),
        "{absent:?}"
    );
    assert!(
        typescript_server_fallback_from("a.ts", root, &options, Some(&bare_anchor)).is_none(),
        "nothing to fall back from"
    );

    let fallback = typescript_server_fallback_from("a.ts", root, &options, Some(&anchor))
        .expect("tsgo route has a tsserver fallback");
    assert_ne!(PathBuf::from(&fallback.command), tsgo);
    assert!(
        format!("{} {:?}", fallback.command, fallback.args).contains("typescript-language-server"),
        "{fallback:?}"
    );
    assert!(
        typescript_server_fallback_from("a.js", root, &options, Some(&anchor)).is_none(),
        "JavaScript never used tsgo"
    );

    let home = TmpDir::new();
    std::fs::create_dir_all(&home).expect("home");
    std::fs::write(
        home.join("lsp-servers.json"),
        r#"{"languageServers":{".ts":{"command":"my-ts","args":[],"languageId":"typescript"}}}"#,
    )
    .expect("user config");
    let user = LspDiscoveryOptions {
        octocode_home: Some(home.to_path_buf()),
        ..LspDiscoveryOptions::default()
    };
    assert!(
        typescript_server_fallback_from("a.ts", root, &user, Some(&anchor)).is_none(),
        "an explicit user entry has no silent fallback"
    );
}

#[cfg(unix)]
#[test]
fn typescript_7_workspace_uses_native_tsc_lsp_and_pins_fallback_tsserver_for_js() {
    use crate::config::catalog::default_server_for_file_from;
    use std::os::unix::fs::PermissionsExt;

    let workspace = TmpDir::new();
    let ts_pkg = workspace.join("node_modules/typescript");
    std::fs::create_dir_all(&ts_pkg).expect("ts pkg dir");
    std::fs::write(
        ts_pkg.join("package.json"),
        r#"{"name":"typescript","version":"7.0.0"}"#,
    )
    .expect("ts7 package.json");
    let bin = workspace.join("node_modules/.bin");
    std::fs::create_dir_all(&bin).expect("bin dir");
    let tsc = bin.join("tsc");
    std::fs::write(&tsc, "#!/bin/sh\n").expect("tsc");
    std::fs::set_permissions(&tsc, std::fs::Permissions::from_mode(0o755)).expect("chmod");

    // Simulate @typescript/typescript6 installed for JS tsserver compatibility.
    let ts6_lib = workspace.join("node_modules/@typescript/typescript6/lib");
    std::fs::create_dir_all(&ts6_lib).expect("ts6 lib");
    let ts6_server = ts6_lib.join("tsserver.js");
    std::fs::write(&ts6_server, "// tsserver 6\n").expect("tsserver.js");

    let root = workspace.to_str().expect("utf-8 root");
    let trusted = LspDiscoveryOptions {
        trust_project_config: true,
        ..LspDiscoveryOptions::default()
    };
    let ts = default_server_for_file_from("a.ts", root, &trusted, None).expect("ts7 route");
    assert_eq!(PathBuf::from(&ts.command), tsc);
    assert_eq!(
        ts.args.as_deref(),
        Some(&["--lsp".to_owned(), "-stdio".to_owned()][..])
    );
    assert!(serves_requests_concurrently(&ts));
    assert_eq!(crate::config::workspace_symbol_limit(&ts), Some(256));
    assert!(
        ts.env
            .as_ref()
            .and_then(|env| env.get("GOMEMLIMIT"))
            .is_some(),
        "tsc --lsp gets GOMEMLIMIT like tsgo: {ts:?}"
    );

    let js = default_server_for_file_from("a.js", root, &trusted, None).expect("js route");
    assert_ne!(PathBuf::from(&js.command), tsc, "JS stays on tsserver");
    let pinned = js
        .initialization_options
        .as_ref()
        .and_then(|opts| opts.pointer("/tsserver/path"))
        .and_then(serde_json::Value::as_str)
        .expect("TS 7 workspace without typescript/lib/tsserver.js pins @typescript/typescript6");
    assert_eq!(
        PathBuf::from(pinned),
        std::fs::canonicalize(&ts6_server).unwrap_or(ts6_server)
    );
}
