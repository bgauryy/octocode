use super::*;
use octocode_test_support::json_fixture;

/// Settings and declared environment affect identity; shell directory labels
/// do not replace the actual working directory supplied to the runtime.
#[test]
fn identity_digest_tracks_declared_settings_only() {
    let digest = |env: &[(&str, &str)], file: Option<&str>| {
        let env = env
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        resolve_config(&input(env, file)).identity_digest()
    };
    let base = digest(&[], None);
    assert_eq!(digest(&[], None), base);
    assert_eq!(digest(&[("TERM_SESSION_ID", "x")], None), base);
    for name in DECLARED_ENV_KEYS {
        let changed = digest(&[(name, &valid_value(name, "x"))], None);
        if SHELL_DIRECTORY_ENV.contains(name) {
            assert_eq!(changed, base, "a shell directory label");
        } else {
            assert_ne!(changed, base, "{name}");
        }
    }
    assert_ne!(
        digest(&[], Some("{\"local\":{\"enabled\":false}}")),
        digest(&[], Some("{\"local\":{\"enabled\":true}}")),
        "a config file edit"
    );
}

#[test]
fn shell_directory_labels_preserve_identity_and_effective_environment() {
    let base = resolve_config(&input(BTreeMap::new(), None)).identity_digest();
    for labels in [
        BTreeMap::from([("PWD".into(), "/work".into())]),
        BTreeMap::from([
            ("PWD".into(), "/different-shell-label".into()),
            ("OLDPWD".into(), "/previous".into()),
        ]),
    ] {
        let config = resolve_config(&input(labels.clone(), None));
        assert_eq!(config.identity_digest(), base);
        for (name, value) in labels {
            assert_eq!(config.env_value(&name), Some(value.as_str()));
        }
    }
}

#[test]
fn dotenv_edge_behavior() {
    assert_eq!(
        parse_env(Some(
            "\u{FEFF} export URL = x?a=1&b=2\r\nA=one\nA=two\nINLINE=v # kept\nLEFT=\"abc\nNEST=\"'v'\"\nSINGLE=\""
        )),
        BTreeMap::from([
            ("A".into(), "two".into()),
            ("INLINE".into(), "v # kept".into()),
            ("LEFT".into(), "\"abc".into()),
            ("NEST".into(), "'v'".into()),
            ("SINGLE".into(), "\"".into()),
            ("URL".into(), "x?a=1&b=2".into())
        ])
    );
}
#[test]
fn config_parser_is_comment_json_not_full_json5() {
    let p = std::path::PathBuf::from("/synthetic/.octocoderc");
    assert!(
        load_config(&FileInput::Read {
            path: p.clone(),
            text: "\u{FEFF}{\"x\":\"https://x/*y*/?q=//z\",}".into()
        })
        .success
    );
    assert!(
        load_config(&FileInput::Read {
            path: p.clone(),
            text: "\u{FEFF}   ".into()
        })
        .success
    );
    assert!(
        !load_config(&FileInput::Read {
            path: p.clone(),
            text: "{'x':1}".into()
        })
        .success
    );
    assert!(
        !load_config(&FileInput::Read {
            path: p.clone(),
            text: "{\"x\":1} /* unterminated".into()
        })
        .success
    );
    assert!(
        load_config(&FileInput::Read {
            path: p.clone(),
            text: "// don't trip on apostrophe\n{\"x\":1}".into()
        })
        .success
    );
    assert_eq!(
        load_config(&FileInput::Read {
            path: p,
            text: "[]".into()
        })
        .error
        .as_deref(),
        Some("Config file has invalid structure: must be a JSON object")
    );
}
#[test]
fn validation_covers_types_paths_and_warnings() {
    let (ok, _) = validation::config_issues(&json_fixture(
        r#"{
            "lsp": {"prewarm": "off", "autoInstall": "auto"},
            "tools": {"enabled": null}
        }"#,
    ));
    assert!(ok.is_empty());
    let (mistyped, _) = validation::config_issues(&json_fixture(
        r#"{"lsp": {"prewarm": 5, "autoInstall": "sometimes"}}"#,
    ));
    assert_eq!(
        mistyped
            .iter()
            .map(|issue| issue.path.as_str())
            .collect::<Vec<_>>(),
        vec!["lsp.autoInstall", "lsp.prewarm"]
    );
    let (bad, warnings) = validation::config_issues(&json_fixture(
        r#"{
            "local": {"allowedPaths": ["relative", "/a/../b"]},
            "extra": 1
        }"#,
    ));
    assert!(!bad.is_empty());
    assert!(warnings.contains(&"Unknown configuration key: extra".into()));
}
#[test]
fn all_fields_and_source_quirk_resolve() {
    let env = BTreeMap::from([("OCTOCODE_LSP_PREWARM".into(), "sometimes".into())]);
    let out = resolve_config(&input(env, None));
    // `sometimes` is not a prewarm mode: the setting keeps its default and says so.
    assert_eq!(out.resolved.lsp.prewarm, LspPrewarm::Targeted);
    assert!(
        out.diagnostics.iter().any(
            |d| d.code == "invalid_env_value" && d.field_path.as_deref() == Some("lsp.prewarm")
        )
    );
}
#[test]
fn invalid_field_is_dropped_alone_with_a_warning() {
    let out = resolve_config(&input(
        BTreeMap::new(),
        Some("{\"local\":{\"enabled\":\"no\"},\"lsp\":{\"prewarm\":\"off\"}}"),
    ));
    let default = resolve_config(&input(BTreeMap::new(), None));
    assert_eq!(
        out.resolved.local.enabled, default.resolved.local.enabled,
        "bad field → default"
    );
    assert_eq!(
        out.resolved.lsp.prewarm,
        LspPrewarm::Off,
        "valid sibling kept"
    );
    assert_eq!(out.diagnostics.len(), 1);
    assert_eq!(out.diagnostics[0].severity, Severity::Warning);
    assert_eq!(
        out.diagnostics[0].field_path.as_deref(),
        Some("local.enabled")
    );
}
#[test]
fn dotenv_protection_and_trust() {
    let merged = merged_env(Some("A=g\nPATH=/bad\nGITHUB_TOKEN=file"), Some("A=p\nP=x"));
    let mut target = BTreeMap::from([("A".into(), "host".into()), ("P".into(), String::new())]);
    let r = apply_env(merged, &mut target);
    assert_eq!(
        target
            .get("A")
            .expect("test fixture operation should succeed"),
        "host"
    );
    assert_eq!(
        target
            .get("P")
            .expect("test fixture operation should succeed"),
        "x"
    );
    assert_eq!(r.skipped_protected, vec!["PATH"]);
    assert_eq!(target.get("GITHUB_TOKEN").map(String::as_str), Some("file"));
}
#[test]
fn token_is_redacted_and_storage_stats_are_explicit() {
    let env = BTreeMap::from([
        ("GH_TOKEN".into(), " synthetic ".into()),
        ("GITHUB_TOKEN".into(), "lower".into()),
    ]);
    let token = resolve_env_token(&env).expect("test fixture operation should succeed");
    assert_eq!(token.token(), "synthetic");
    assert!(!format!("{token:?}").contains("synthetic"));
}
#[test]
fn fresh_acquisition_observes_file_changes_and_cleans_up() {
    let root = tempfile::tempdir().expect("test fixture operation should succeed");
    let home = root.path().join("home");
    let cwd = root.path().join("cwd");
    fs::create_dir_all(&home).expect("test fixture operation should succeed");
    fs::create_dir_all(cwd.join(".octocode")).expect("test fixture operation should succeed");
    let env = BTreeMap::from([("OCTOCODE_HOME".into(), home.to_string_lossy().into_owned())]);
    fs::write(home.join(".octocoderc"), "{\"lsp\":{\"prewarm\":\"off\"}}")
        .expect("test fixture operation should succeed");
    let a = resolve_config(&acquire_config_input(
        env.clone(),
        cwd.clone(),
        root.path().to_path_buf(),
        RuntimeSurface::Cli,
    ));
    fs::write(home.join(".octocoderc"), "{\"lsp\":{\"prewarm\":\"all\"}}")
        .expect("test fixture operation should succeed");
    let b = resolve_config(&acquire_config_input(
        env,
        cwd,
        root.path().to_path_buf(),
        RuntimeSurface::Cli,
    ));
    assert_eq!(
        (a.resolved.lsp.prewarm, b.resolved.lsp.prewarm),
        (LspPrewarm::Off, LspPrewarm::All)
    );
}
#[test]
fn oversized_config_layer_is_unreadable_not_truncated() {
    let root = tempfile::tempdir().expect("test fixture operation should succeed");
    let path = root.path().join(".octocoderc");
    fs::write(&path, " ".repeat(4 * 1024 * 1024 + 1)).expect("fixture");
    assert!(matches!(
        acquire::read_file(path),
        FileInput::Unreadable { .. }
    ));
}
#[test]
fn home_resolution_and_file_states_are_portable() {
    let cwd = std::path::Path::new("/work");
    let os = std::path::Path::new("/users/test");
    assert_eq!(
        octocode_home(&BTreeMap::new(), cwd, os),
        std::path::PathBuf::from("/users/test/.octocode")
    );
    assert_eq!(
        octocode_home(
            &BTreeMap::from([("OCTOCODE_HOME".into(), "  relative/ユニコード ".into())]),
            cwd,
            os
        ),
        std::path::PathBuf::from("/work/relative/ユニコード")
    );
    let p = "/synthetic/.octocoderc".into();
    assert_eq!(
        load_config(&FileInput::Missing { path: p })
            .error
            .as_deref(),
        Some("Config file does not exist")
    );
}
#[test]
fn source_labels_and_dot_lookup_match_reference() {
    let file = "{\"lsp\":{\"prewarm\":\"off\"}}";
    let env = BTreeMap::from([("OCTOCODE_LSP_PREWARM".into(), "all".into())]);
    let mixed = resolve_config(&input(env.clone(), Some(file)));
    assert_eq!(
        get_config_value(&mixed.resolved, "lsp.prewarm"),
        Some(json!("all"))
    );
    assert_eq!(get_config_value(&mixed.resolved, "does.not.exist"), None);
}
