use super::*;

/// The process identity of a CLI started with `env` (and `OCTOCODE_HOME` =
/// `home`), as it sends it.
fn process_of(home: &Path, env: &[(&str, &str)]) -> String {
    let mut vars: BTreeMap<String, String> = env
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    vars.entry("OCTOCODE_HOME".into())
        .or_insert_with(|| home.to_string_lossy().into_owned());
    process_identity(&served_env(vars))
}

/// A `cd` changes the shell's directory variables only: the call keeps
/// its runtime. Any other variable is another runtime.
#[test]
fn a_cd_keeps_the_runtime_of_a_directory() {
    let runtime = |env: &[(&str, &str)]| {
        let env = env
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        env_digest(&served_env(env))
    };
    let base = runtime(&[("GH_CONFIG_DIR", "/a"), ("PWD", "/w"), ("OLDPWD", "/x")]);
    assert_eq!(
        runtime(&[("GH_CONFIG_DIR", "/a"), ("PWD", "/w/sub"), ("OLDPWD", "/w")]),
        base
    );
    assert_eq!(runtime(&[("GH_CONFIG_DIR", "/a")]), base);
    assert_ne!(runtime(&[("GH_CONFIG_DIR", "/b"), ("PWD", "/w")]), base);
}

/// A server is keyed by the build, the workspace and the environment the
/// engine reads from the server's own process; nothing else. The shell's
/// `PWD`, a variable nothing reads, a token and every setting leave it
/// alone, and two directories of one repository share a server.
#[test]
fn the_server_key_covers_the_build_the_workspace_and_the_process_environment() {
    let home = tempfile::tempdir().expect("home");
    let repo = tempfile::tempdir().expect("repo");
    std::fs::create_dir_all(repo.path().join(".git")).expect("git");
    let (a, b) = (repo.path().join("a"), repo.path().join("b"));
    std::fs::create_dir_all(&a).expect("a");
    std::fs::create_dir_all(&b).expect("b");
    let key = |cwd: &Path, env: &[(&str, &str)]| {
        server_key("exe|1|2", &workspace_of(cwd), &process_of(home.path(), env))
    };
    let base = key(&a, &[("GITHUB_TOKEN", "t1")]);
    assert_eq!(base.len(), 16);
    assert!(!base.contains("t1"));
    assert_eq!(key(&a, &[("GITHUB_TOKEN", "t1")]), base);
    // One server for two directories of one repository.
    assert_eq!(key(&b, &[("GITHUB_TOKEN", "t1")]), base);
    assert_eq!(workspace_of(&a), repo.path());
    let other_home = tempfile::tempdir().expect("other home");
    let other_home = other_home.path().to_string_lossy().into_owned();
    for (what, env) in [
        ("PWD", vec![("GITHUB_TOKEN", "t1"), ("PWD", "/elsewhere")]),
        (
            "an unrelated variable",
            vec![("GITHUB_TOKEN", "t1"), ("TERM_SESSION_ID", "x")],
        ),
        (
            "an unread OCTOCODE_ variable",
            vec![("GITHUB_TOKEN", "t1"), ("OCTOCODE_X", "1")],
        ),
        // Configuration keys the runtime, not the server.
        ("token", vec![("GITHUB_TOKEN", "t2")]),
        ("token source", vec![("GH_TOKEN", "t1")]),
        ("no token", vec![]),
        (
            "OCTOCODE_ENABLE_LOCAL",
            vec![("GITHUB_TOKEN", "t1"), ("OCTOCODE_ENABLE_LOCAL", "true")],
        ),
        (
            "OCTOCODE_HOME",
            vec![("GITHUB_TOKEN", "t1"), ("OCTOCODE_HOME", &other_home)],
        ),
    ] {
        assert_eq!(key(&a, &env), base, "{what}");
    }
    // Every variable the engine reads from the server's own process (the
    // home directory: `HOME`, `USERPROFILE`) and every proxy and trust-store
    // variable: a call cannot bring its own value, so another value is
    // another server.
    for name in octocode_engine::process_env::PROCESS_ENV
        .iter()
        .chain(octocode_io::http::NETWORK_ENV)
    {
        assert_ne!(
            key(&a, &[("GITHUB_TOKEN", "t1"), (name, "/elsewhere")]),
            base,
            "{name}"
        );
    }
    // A variable a call carries to language-server discovery and start
    // (`PATH`, `LANG`, the toolchain variables) keys the runtime, not the
    // server: a GUI-launched MCP server and a terminal's CLI share one.
    for name in octocode_engine::process_env::CALL_ENV
        .iter()
        .filter(|name| !octocode_engine::process_env::declares(name))
    {
        assert_eq!(
            key(&a, &[("GITHUB_TOKEN", "t1"), (name, "/elsewhere")]),
            base,
            "{name}"
        );
    }
    // Another repository, another build.
    let env = [("GITHUB_TOKEN", "t1")];
    let elsewhere = tempfile::tempdir().expect("elsewhere");
    assert_ne!(key(elsewhere.path(), &env), key(&b, &env), "workspace");
    let process = process_of(home.path(), &env);
    assert_ne!(
        server_key("exe|1|3", &workspace_of(&b), &process),
        server_key("exe|1|2", &workspace_of(&b), &process),
        "build"
    );
}

/// Identifiable sandboxes are part of process identity, so of the server key;
/// unidentifiable sandboxes (Seatbelt, `NoNewPrivs`) bypass warm servers in
/// `client.rs` and emit no server-splitting key of their own.
#[test]
fn the_sandbox_keys_the_server() {
    let env: BTreeMap<String, String> = [("HOME".to_owned(), "/home/a".to_owned())].into();
    let key = |sandbox: &str| {
        server_key(
            "exe|1|2",
            Path::new("/w"),
            &process_identity_in(&env, sandbox),
        )
    };
    assert_eq!(key("seatbelt=0"), key("seatbelt=0"));
    assert_ne!(key("seatbelt=0"), key(""));
    assert_ne!(key("mounts=mnt:[1]"), key("mounts=mnt:[2]"));
    assert_eq!(
        process_identity(&env),
        process_identity_in(&env, super::super::sandbox::current()),
        "a process keys by its own sandbox"
    );
}

#[test]
fn seatbelt_sandbox_bypasses_warm_server_and_emits_no_dead_key() {
    use super::super::sandbox::from_seatbelt;

    let unsandboxed = from_seatbelt(0);
    assert!(unsandboxed.identifiable, "{unsandboxed:?}");
    assert_eq!(unsandboxed.key, "seatbelt=0");

    for code in [1, -1] {
        let confined = from_seatbelt(code);
        assert!(!confined.identifiable, "code={code}: {confined:?}");
        assert_eq!(
            confined.key, "",
            "unidentifiable Seatbelt confinement (code={code}) must not format a dead key"
        );
    }
}

/// Linux confinement from `/proc`: a plain host and a container's default
/// seccomp profile share warm servers by their key; no-new-privileges
/// (Landlock, bubblewrap) or an unreadable `/proc` runs in process; another
/// mount namespace or security label is another key.
#[test]
fn linux_confinement_decides_the_key_and_whether_a_server_is_shared() {
    use super::super::sandbox::from_proc;
    let status = |seccomp: &str, nnp: &str| {
        format!("Name:\toctocode-mcp\nNoNewPrivs:\t{nnp}\nSeccomp:\t{seccomp}\n")
    };
    let host = from_proc(&status("0", "0"), "mnt:[4026531841]", "unconfined\n");
    assert!(host.identifiable, "{host:?}");
    let container = from_proc(
        &status("2", "0"),
        "mnt:[4026532200]",
        "docker-default (enforce)",
    );
    assert!(container.identifiable, "{container:?}");
    for (what, sandbox) in [
        (
            "Landlock",
            from_proc(&status("2", "1"), "mnt:[4026531841]", ""),
        ),
        (
            "bubblewrap",
            from_proc(&status("2", "1"), "mnt:[4026532300]", ""),
        ),
        ("no /proc", from_proc("", "", "")),
    ] {
        assert!(!sandbox.identifiable, "{what}: {sandbox:?}");
    }
    let other_mounts = from_proc(&status("0", "0"), "mnt:[4026532999]", "unconfined\n");
    let other_label = from_proc(&status("0", "0"), "mnt:[4026531841]", "snap.x (enforce)");
    assert_ne!(host.key, other_mounts.key, "mount namespace");
    assert_ne!(host.key, other_label.key, "security label");
    assert_ne!(host.key, container.key, "seccomp mode");
    assert_eq!(
        host.key,
        from_proc(&status("0", "0"), "mnt:[4026531841]", "unconfined").key,
        "one confinement, one key"
    );
}

/// Only a denied configuration file splits a server: a file read or missing
/// leaves the key alone, and which file is denied matters.
#[test]
fn a_denied_configuration_file_and_only_that_splits_the_server() {
    use octocode_runtime_base::config::{FileInput, acquire_config_input};
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    let env: BTreeMap<String, String> = [(
        "OCTOCODE_HOME".to_owned(),
        home.path().to_string_lossy().into_owned(),
    )]
    .into();
    let input = || {
        acquire_config_input(
            env.clone(),
            cwd.path().to_path_buf(),
            home.path().to_path_buf(),
            Surface::Cli.runtime(),
        )
    };
    assert_eq!(config_access(&input()), "", "every file missing");
    std::fs::write(home.path().join(".env"), "OCTOCODE_REDACT_EMAILS=true\n").expect(".env");
    assert_eq!(config_access(&input()), "", "a file read");
    let denied = |pick: fn(&mut octocode_runtime_base::config::ConfigInput) -> &mut FileInput| {
        let mut input = input();
        let file = pick(&mut input);
        *file = FileInput::Unreadable {
            path: file.path().clone(),
            kind: "Operation not permitted".into(),
        };
        config_access(&input)
    };
    let home_env = denied(|input| &mut input.global_env);
    let home_rc = denied(|input| &mut input.config_file);
    assert_ne!(home_env, "");
    assert_ne!(home_rc, "");
    assert_ne!(home_env, home_rc, "which file is denied");
}

/// The configuration (token, `OCTOCODE_*` settings, the home `.env`, the
/// home and workspace `.octocoderc` files) is the runtime's identity: each
/// changes it, and none changes the server's key.
#[test]
fn configuration_keys_the_runtime_and_not_the_server() {
    let home = tempfile::tempdir().expect("home");
    let repo = tempfile::tempdir().expect("repo");
    std::fs::create_dir_all(repo.path().join(".git")).expect("git");
    let cwd = repo.path().join("a");
    std::fs::create_dir_all(&cwd).expect("cwd");
    let env = [("GITHUB_TOKEN", "t1")];
    let key = || {
        server_key(
            "exe|1|2",
            &workspace_of(&cwd),
            &process_of(home.path(), &env),
        )
    };
    let (server, runtime) = (key(), identity(home.path(), &cwd, &env).1);
    let other_home = tempfile::tempdir().expect("other home");
    let other_home = other_home.path().to_string_lossy().into_owned();
    for (what, vars) in [
        ("token", vec![("GITHUB_TOKEN", "t2")]),
        ("token source", vec![("GH_TOKEN", "t1")]),
        ("no token", vec![]),
        (
            "OCTOCODE_ENABLE_LOCAL",
            vec![("GITHUB_TOKEN", "t1"), ("OCTOCODE_ENABLE_LOCAL", "true")],
        ),
        (
            "OCTOCODE_HOME",
            vec![("GITHUB_TOKEN", "t1"), ("OCTOCODE_HOME", &other_home)],
        ),
    ] {
        assert_ne!(identity(home.path(), &cwd, &vars).1, runtime, "{what}");
    }
    let mut last = runtime;
    for (what, path, text) in [
        (
            "home .env",
            home.path().join(".env"),
            "OCTOCODE_REDACT_EMAILS=true\n",
        ),
        (
            "home .octocoderc",
            home.path().join(".octocoderc"),
            "{\"local\":{\"enabled\":true}}",
        ),
        (
            "workspace .octocoderc",
            cwd.join(".octocode/.octocoderc"),
            "{\"lsp\":{\"prewarm\":\"off\"}}",
        ),
    ] {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(&path, text).expect(what);
        let now = identity(home.path(), &cwd, &env).1;
        assert_ne!(now, last, "{what}");
        last = now;
        assert_eq!(key(), server, "{what} leaves the server key");
    }
}

/// Another version of the program is another build, whatever its file.
#[test]
fn different_versions_do_not_share_a_server() {
    let dir = tempfile::tempdir().expect("dir");
    let file = dir.path().join("octocode-mcp");
    std::fs::write(&file, b"one build").expect("binary");
    let meta = std::fs::metadata(&file).expect("meta");
    assert_ne!(
        file_identity(&meta, "20.2.0"),
        file_identity(&meta, "20.2.1")
    );
    assert_eq!(
        file_identity(&meta, "20.2.0"),
        file_identity(&meta, "20.2.0")
    );
    let built = file_identity(&meta, "20.2.0").expect("file identity");
    assert!(built.contains(env!("OCTOCODE_BUILD_IDENTITY")), "{built}");
    assert!(
        built.contains(octocode_contract_types::TOOL_TYPES_CONTRACT_FINGERPRINT),
        "{built}"
    );
}

/// A symlink to the binary, and a spelling of its path through `..`, key
/// the same build as its real path: they reach one server. A rebuild (new
/// contents) is another build.
#[test]
fn every_path_to_one_binary_is_one_build() {
    let dir = tempfile::tempdir().expect("dir");
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).expect("bin");
    let real = bin.join("octocode-mcp");
    std::fs::write(&real, b"build one").expect("binary");
    let link = dir.path().join("octocode-mcp-link");
    std::os::unix::fs::symlink(&real, &link).expect("symlink");
    let identity = build_identity(&real).expect("real path");
    assert_eq!(build_identity(&link), Some(identity.clone()));
    assert_eq!(
        build_identity(&bin.join("..").join("bin").join("octocode-mcp")),
        Some(identity.clone())
    );
    std::fs::write(&real, b"build two, rebuilt").expect("rebuild");
    assert_ne!(build_identity(&link), Some(identity));
}

/// A hard link is the same build: one file, one server. A copy is another
/// file with its own server, though its bytes are equal.
#[test]
fn a_hard_link_is_one_build_and_a_copy_is_another() {
    let dir = tempfile::tempdir().expect("dir");
    let real = dir.path().join("octocode-mcp");
    std::fs::write(&real, b"one build").expect("binary");
    let linked = dir.path().join("octocode-mcp-linked");
    std::fs::hard_link(&real, &linked).expect("hard link");
    let copied = dir.path().join("octocode-mcp-copied");
    std::fs::copy(&real, &copied).expect("copy");
    let identity = build_identity(&real).expect("real");
    assert_eq!(build_identity(&linked), Some(identity.clone()));
    assert_ne!(build_identity(&copied), Some(identity));
}

/// Memory storage or `storage.cache = false` runs the call in process: no
/// warm server is started or reused. `ghCloneRepo` keeps following
/// `storage.mode` alone.
#[test]
fn only_persistent_cached_calls_use_a_warm_server() {
    use octocode_runtime_base::config::is_persistent_storage_enabled;
    let home = tempfile::tempdir().expect("home");
    let cwd = tempfile::tempdir().expect("cwd");
    for (env, warm, persistent) in [
        (&[][..], true, true),
        (&[("OCTOCODE_CACHE", "false")][..], false, true),
        (&[("OCTOCODE_STORAGE_MODE", "memory")][..], false, false),
    ] {
        let (config, _) = identity(home.path(), cwd.path(), env);
        assert_eq!(serves_warm(&config.resolved), warm, "{env:?}");
        assert_eq!(
            is_persistent_storage_enabled(&config.resolved),
            persistent,
            "{env:?}"
        );
    }
}

/// The route `surface` resolves in `cwd` with `home` as its Octocode home:
/// what the CLI resolves for its call, or an MCP session at its start.
fn route_for(surface: Surface, home: &Path, cwd: &Path) -> Remote {
    use octocode_runtime_base::config::{acquire_config_input, resolve_config};
    let env = served_env(BTreeMap::from([(
        "OCTOCODE_HOME".to_owned(),
        home.to_string_lossy().into_owned(),
    )]));
    let input = acquire_config_input(
        env.clone(),
        cwd.to_path_buf(),
        home.to_path_buf(),
        surface.runtime(),
    );
    let config = resolve_config(&input);
    Remote::from_target(Target {
        socket: home.join("started.sock"),
        cwd: cwd.to_path_buf(),
        workspace: workspace_of(cwd),
        os_home: home.to_path_buf(),
        surface,
        startup_exe: "exe|1|2".to_owned(),
        identity: call_identity(&config),
        process: process_identity(&env),
        env,
        config,
    })
    .expect("a route")
}

/// A configuration file that changes mid-session reroutes the CLI's next
/// call, which reads the files as they are, and leaves an MCP session on
/// the route it started with: its runtime keeps the configuration it read
/// at start, so a warm call answers under that one too.
#[test]
fn a_changed_configuration_reroutes_the_cli_and_not_an_mcp_session() {
    let home = tempfile::tempdir().expect("home");
    let repo = tempfile::tempdir().expect("repo");
    std::fs::create_dir_all(repo.path().join(".git")).expect("git");
    let cwd = repo.path().join("a");
    std::fs::create_dir_all(&cwd).expect("cwd");
    let cli = route_for(Surface::Cli, home.path(), &cwd);
    let mcp = route_for(Surface::Mcp, home.path(), &cwd);
    let cli_start = cli.current_route().expect("a CLI route");
    let mcp_start = mcp.current_route().expect("an MCP route");
    assert_eq!(cli.current_route().as_ref(), Some(&cli_start), "unchanged");

    std::fs::write(home.path().join(".env"), "OCTOCODE_REDACT_EMAILS=true\n").expect("home .env");
    let (_, cli_now) = cli.current_route().expect("a CLI route");
    assert_ne!(cli_now, cli_start.1, "the CLI resolves the changed files");
    assert_eq!(
        mcp.current_route(),
        Some(mcp_start),
        "the MCP session keeps its start route"
    );
}
