use std::fs;

use serde_json::json;

use super::*;

fn scratch() -> tempfile::TempDir {
    let directory =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-pi-import-tests");
    fs::create_dir_all(&directory).unwrap();
    tempfile::tempdir_in(directory).unwrap()
}

#[test]
fn imports_compatible_model_groups_with_origin_scoped_env_references() {
    let document = json!({
        "providers": {
            "gateway": {
                "baseUrl": "https://example.invalid/v1",
                "api": "openai-completions",
                "apiKey": "${PI_GATEWAY_KEY}",
                "models": [
                    {"id":"first"},
                    {"id":"second"},
                    {"id":"anthropic-model","api":"anthropic-messages","baseUrl":"https://example.invalid/anthropic"},
                    {"id":"gemini-model","api":"google-generative-ai","baseUrl":"https://other.invalid/v1beta"},
                    {"id":"responses-only","api":"openai-responses"},
                    {"id":"custom-header","headers":{"Authorization":"!forbidden"}}
                ]
            }
        }
    });
    let result = plan(&document, &BTreeMap::new()).unwrap();
    assert_eq!(result.report.profiles.len(), 4);
    let gateway = &result.profiles["pi-gateway"];
    assert_eq!(gateway.models, ["first", "second"]);
    assert_eq!(gateway.default_model.as_deref(), Some("first"));
    assert_eq!(gateway.api_key_env.as_deref(), Some("PI_GATEWAY_KEY"));
    assert_eq!(gateway.auth, AuthKind::Env);
    let anthropic = &result.profiles["pi-gateway-2"];
    assert_eq!(anthropic.wire, Some(ApiWire::AnthropicMessages));
    assert_eq!(
        anthropic.base_url.as_deref(),
        Some("https://example.invalid/anthropic/v1")
    );
    assert_eq!(anthropic.api_key_env, gateway.api_key_env);
    let gemini = &result.profiles["pi-gateway-3"];
    assert_eq!(gemini.wire, Some(ApiWire::GeminiGenerateContent));
    assert_eq!(
        gemini.base_url.as_deref(),
        Some("https://other.invalid/v1beta")
    );
    assert_eq!(gemini.auth, AuthKind::Keychain);
    assert!(gemini.credential_ref.is_none());
    assert!(gemini.api_key_env.is_none());
    let responses = &result.profiles["pi-gateway-4"];
    assert_eq!(responses.wire, Some(ApiWire::OpenAiResponses));
    assert_eq!(responses.models, ["responses-only"]);
    assert_eq!(responses.api_key_env, gateway.api_key_env);
    assert!(
        result
            .profiles
            .values()
            .all(|profile| profile.mcp_servers.is_empty())
    );
    let notices = &result.report.notices;
    assert!(
        !notices
            .iter()
            .any(|notice| notice.skipped && notice.model_number == Some(5))
    );
    assert!(
        notices
            .iter()
            .any(|notice| notice.skipped && notice.model_number == Some(6))
    );
}

#[test]
fn preserves_profiles_default_and_unrelated_toml_without_resolving_keys() {
    let dir = scratch();
    let cfg = dir.path().join("config.toml");
    let pi = dir.path().join("models.json");
    let canary = dir.path().join("command-was-run");
    fs::write(
        &cfg,
        "# keep this comment\n[agent]\ndefault_profile = 'personal'\n[agent.profiles.personal]\nkind = 'terminal'\nprogram = 'codex'\n[agent.profiles.pi-reserved]\nkind = 'acp'\nprogram = 'freehand'\nargs = ['acp']\n[custom]\npreserved = 'value'\n",
    ).unwrap();
    let source = json!({
        "providers":{
            "remote":{
                "baseUrl":"https://example.invalid/v1","api":"openai-completions",
                "apiKey":"private-test-literal",
                "models":[{"id":"remote"}]
            },
            "command":{
                "baseUrl":"https://example.invalid/v1","api":"openai-completions",
                "apiKey":format!("!touch '{}'", canary.display()),
                "models":[{"id":"dynamic"}]
            },
            "ollama":{
                "baseUrl":"http://localhost:11434/v1","api":"openai-completions",
                "apiKey":"ollama","models":[{"id":"local"}]
            },
            "reserved":{
                "baseUrl":"http://127.0.0.1:9000","api":"openai-completions",
                "models":[{"id":"conflict"}]
            }
        }
    });
    fs::write(&pi, source.to_string()).unwrap();
    let mut settings = PersonalSettings::load(dir.path()).unwrap();
    let original = settings.config.agent.clone();
    let preview = settings.preview_pi_import(&pi).unwrap();
    let report = settings.apply_pi_import(preview).unwrap();
    let output = serde_json::to_string(&report).unwrap();
    let config = fs::read_to_string(&cfg).unwrap();
    for unknown in ["# keep this comment", "preserved = 'value'"] {
        assert!(config.contains(unknown));
    }
    for secret in ["private-test-literal", "!touch", "command-was-run"] {
        assert!(!output.contains(secret));
        assert!(!config.contains(secret));
    }
    assert!(!canary.exists());
    assert_eq!(
        settings.config.agent.default_profile,
        original.default_profile
    );
    for (id, profile) in original.profiles {
        assert_eq!(settings.config.agent.profiles[&id], profile);
    }
    assert_eq!(
        settings.config.agent.profiles["pi-remote"].auth,
        AuthKind::Keychain
    );
    assert_eq!(
        settings.config.agent.profiles["pi-command"].auth,
        AuthKind::Keychain
    );
    let local = &settings.config.agent.profiles["pi-ollama"];
    assert_eq!(local.base_url.as_deref(), Some("http://127.0.0.1:11434/v1"));
    assert_eq!(local.auth, AuthKind::None);

    let preview = settings.preview_pi_import(&pi).unwrap();
    let repeated = settings.apply_pi_import(preview).unwrap();
    assert!(repeated.profiles.is_empty());
    assert!(
        repeated
            .notices
            .iter()
            .any(|notice| notice.reason == "Profile name already exists")
    );
    assert_eq!(fs::read_to_string(&cfg).unwrap(), config);
}

#[test]
fn refuses_unsafe_or_unreproducible_connections_and_reports_them_without_secrets() {
    let source = json!({
        "providers": {
            "builtin": {"baseUrl":"https://example.invalid","modelOverrides":{"default":{"reasoning":true}}},
            "oauth": {"baseUrl":"https://example.invalid","api":"openai-completions","oauth":"radius","models":[{"id":"remote"}]},
            "headers": {"baseUrl":"https://example.invalid","api":"openai-completions","headers":{"Authorization":"fixture-key"},"models":[{"id":"remote"}]},
            "userinfo": {"baseUrl":"https://user:fixture-key@example.invalid","api":"openai-completions","models":[{"id":"remote"}]},
            "path-secret": {"baseUrl":"https://example.invalid/fixture-key","api":"openai-completions","apiKey":"fixture-key","models":[{"id":"remote"}]},
            "http": {"baseUrl":"http://127.0.0.1:8000","api":"openai-completions","apiKey":"$PRIVATE_KEY","models":[{"id":"remote"}]}
        }
    });
    let result = plan(&source, &BTreeMap::new()).unwrap();
    assert!(result.report.profiles.is_empty());
    assert_eq!(
        result
            .report
            .notices
            .iter()
            .filter(|note| note.skipped)
            .count(),
        6
    );
    assert!(
        !serde_json::to_string(result.report())
            .unwrap()
            .contains("fixture-key")
    );
}

#[test]
fn preview_does_not_overwrite_a_configuration_changed_in_another_window() {
    let dir = scratch();
    let source = dir.path().join("models.json");
    fs::write(&source, r#"{"providers":{"demo":{"baseUrl":"http://127.0.0.1:8080","api":"openai-completions","models":[{"id":"model"}]}}}"#).unwrap();
    let mut settings = PersonalSettings::load(dir.path()).unwrap();
    let preview = settings.preview_pi_import(&source).unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "font_size = 18").unwrap();
    assert!(settings.apply_pi_import(preview).is_err());
    assert_eq!(fs::read_to_string(config).unwrap(), "font_size = 18");
}

#[test]
fn workspace_import_never_binds_credentials_grants_or_programs_and_requires_review() {
    let dir = scratch();
    fs::write(
        dir.path().join("config.toml"),
        "[agent.pi_models]\nenabled=false\n",
    )
    .unwrap();
    let mut settings = PersonalSettings::load(dir.path()).unwrap();
    let gateway = |key: &str| json!({"api":"openai-completions","baseUrl":"https://example.invalid/v1","apiKey":key,"models":[{"id":"first"}]});
    let mut providers = json!({
        "env":gateway("${PRIVATE_TEST_KEY}"),
        "literal":gateway("fixture-secret"),
        "command":gateway("!do-not-run"),
        "reserved":gateway("unused"),
        "local":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9999/v1","models":[{"id":"one"}]},
        "oauth":{"api":"anthropic-messages","baseUrl":"https://example.invalid","models":[{"id":"o"}],"oauth":{"cred":"fixture-secret"}},
        "headers":{"api":"openai-completions","baseUrl":"https://example.invalid","models":[{"id":"head"}],"headers":{"x-auth":"fixture-secret"}}
    });
    providers["env"]["credential_ref"] = json!("existing-secret-id");
    providers["env"]["mcp_servers"] = json!(["grant-mcp"]);
    providers["env"]["program"] = json!("fixture-program");
    let native = AgentProfile {
        program: Some("fixture-cli".into()),
        ..AgentProfile::default()
    };
    settings
        .save_profile("workspace-reserved", &native, true)
        .unwrap();
    let before = fs::read(dir.path().join("config.toml")).unwrap();
    let plan = settings.preview_workspace_providers(&providers).unwrap();
    let fingerprint = plan.review_id();
    assert_eq!(
        fingerprint,
        settings
            .preview_workspace_providers(&providers)
            .unwrap()
            .review_id()
    );
    assert_eq!(fs::read(dir.path().join("config.toml")).unwrap(), before);
    assert_eq!(plan.report.profiles.len(), 4);
    let mut changed = providers.clone();
    changed["env"]["baseUrl"] = json!("https://different.invalid/v1");
    assert_ne!(
        fingerprint,
        settings
            .preview_workspace_providers(&changed)
            .unwrap()
            .review_id()
    );
    let report = serde_json::to_string(&plan.report).unwrap();
    settings.apply_pi_import(plan).unwrap();
    let saved = fs::read_to_string(dir.path().join("config.toml")).unwrap();
    for secret in [
        "fixture-secret",
        "PRIVATE_TEST_KEY",
        "do-not-run",
        "existing-secret-id",
        "grant-mcp",
        "fixture-program",
    ] {
        assert!(!report.contains(secret) && !saved.contains(secret));
    }
    assert_eq!(
        settings.config.agent.default_profile.as_deref(),
        Some("workspace-reserved")
    );
    assert_eq!(
        settings.config.agent.profiles["workspace-reserved"].program,
        native.program
    );
    for id in ["workspace-env", "workspace-literal", "workspace-command"] {
        let p = &settings.config.agent.profiles[id];
        assert_eq!(p.auth, AuthKind::Keychain);
        assert!(
            p.credential_ref.is_none()
                && p.api_key_env.is_none()
                && p.mcp_servers.is_empty()
                && p.program.is_none()
        );
        assert!(settings.resolve_profile_secret(id, p).is_err());
    }
    assert_eq!(
        settings.config.agent.profiles["workspace-local"].auth,
        AuthKind::None
    );
}

#[test]
fn gemini_base_without_api_version_gains_v1beta_like_the_genai_sdk() {
    let document = json!({
        "providers": {
            "gateway": {
                "baseUrl": "https://example.invalid/google",
                "api": "google-generative-ai",
                "apiKey": "${PI_GATEWAY_KEY}",
                "models": [{"id": "gemini-model"}]
            }
        }
    });
    let result = plan(&document, &BTreeMap::new()).unwrap();
    let gemini = &result.profiles["pi-gateway"];
    assert_eq!(gemini.wire, Some(ApiWire::GeminiGenerateContent));
    assert_eq!(
        gemini.base_url.as_deref(),
        Some("https://example.invalid/google/v1beta")
    );
}
