use std::fs;
use std::path::Path;

use super::*;
use crate::Config;

fn scratch() -> tempfile::TempDir {
    let scratch =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-config-tests");
    fs::create_dir_all(&scratch).unwrap();
    tempfile::tempdir_in(scratch).unwrap()
}

fn api(url: &str, auth: AuthKind) -> AgentProfile {
    AgentProfile {
        kind: AgentKind::Api,
        wire: Some(ApiWire::OpenAiChat),
        base_url: Some(url.to_owned()),
        auth,
        models: vec!["code".to_owned()],
        default_model: Some("code".to_owned()),
        ..AgentProfile::default()
    }
}

#[test]
fn wasm_hooks_survive_personal_profile_save_and_removal() {
    let mut value = serde_json::to_value(api("http://127.0.0.1:8080", AuthKind::None)).unwrap();
    value["hooks"] = serde_json::json!([{
        "event": "before-tool", "wasm_path": ".tinyeditor/hooks/check.wasm", "tools": ["write"]
    }]);
    let profile: AgentProfile = serde_json::from_value(value.clone()).unwrap();
    profile.validate().unwrap();
    let dir = scratch();
    let mut settings = PersonalSettings::load(dir.path()).unwrap();
    settings.save_profile("hooked", &profile, true).unwrap();
    let loaded = PersonalSettings::load(dir.path()).unwrap();
    assert_eq!(
        serde_json::to_value(&loaded.config.agent.profiles["hooked"]).unwrap()["hooks"],
        value["hooks"]
    );
    settings
        .save_profile(
            "hooked",
            &api("http://127.0.0.1:8080", AuthKind::None),
            true,
        )
        .unwrap();
    let loaded = PersonalSettings::load(dir.path()).unwrap();
    assert!(
        serde_json::to_value(&loaded.config.agent.profiles["hooked"])
            .unwrap()
            .get("hooks")
            .is_none()
    );
}

#[test]
fn one_hour_anthropic_cache_is_opt_in_and_profile_scoped() {
    let mut profile = api("https://api.anthropic.com/v1", AuthKind::Env);
    profile.api_key_env = Some("FIXTURE_API_KEY".into());
    profile.wire = Some(ApiWire::AnthropicMessages);
    assert!(
        !serde_json::to_string(&profile)
            .unwrap()
            .contains("anthropic_cache_one_hour")
    );
    profile.anthropic_cache_one_hour = true;
    profile.adaptive_thinking = true;
    profile.max_turn_input_tokens = Some(250_000);
    profile.max_turn_requests = Some(24);
    profile.validate().unwrap();
    let restored: AgentProfile =
        serde_json::from_value(serde_json::to_value(&profile).unwrap()).unwrap();
    assert!(restored.anthropic_cache_one_hour && restored.adaptive_thinking);
    assert_eq!(restored.max_turn_input_tokens, Some(250_000));
    assert_eq!(restored.max_turn_requests, Some(24));

    let dir = scratch();
    let mut settings = PersonalSettings::load(dir.path()).unwrap();
    settings.save_profile("claude", &profile, true).unwrap();
    let reloaded = PersonalSettings::load(dir.path()).unwrap();
    let saved = &reloaded.config.agent.profiles["claude"];
    assert!(saved.anthropic_cache_one_hour && saved.adaptive_thinking);
    assert_eq!(saved.max_turn_input_tokens, Some(250_000));
    assert_eq!(saved.max_turn_requests, Some(24));

    profile.wire = Some(ApiWire::OpenAiChat);
    assert!(profile.validate().is_err());
    profile.wire = Some(ApiWire::AnthropicMessages);
    profile.base_url = Some("https://another.example/v1".into());
    assert!(profile.validate().is_err());
}

#[test]
fn config_requires_secure_endpoints_and_consistent_references() {
    assert_eq!(
        canonical_endpoint("https://EXAMPLE.invalid:443/v1", false)
            .unwrap()
            .as_str(),
        "https://example.invalid/v1"
    );
    assert!(canonical_endpoint("http://[::1]:8080", true).is_ok());
    for url in [
        "http://example.invalid",
        "https://user:secret@example.invalid",
        "https://example.invalid?secret=token",
        "https://example.invalid#secret",
        "https:////example.invalid",
        "https://example.invalid\\evil.invalid",
    ] {
        let err = canonical_endpoint(url, true).unwrap_err().to_string();
        assert!(!err.contains("secret"), "{err}");
    }
    assert!(
        api("https://example.invalid", AuthKind::None)
            .validate()
            .is_err()
    );
    assert!(
        api("http://127.0.0.1:9000", AuthKind::None)
            .validate()
            .is_ok()
    );
    assert!(
        api("http://127.0.0.1:9000", AuthKind::Keychain)
            .validate()
            .is_err()
    );

    let valid = r#"
        [agent]
        default_profile = "local"
        [agent.profiles.local]
        kind = "api"
        wire = "openai-chat"
        base_url = "http://127.0.0.1:8080/v1"
        auth = "none"
        models = ["code"]
        default_model = "code"
        [mcp.servers.docs]
        transport = "streamable-http"
        url = "https://docs.example.invalid/mcp"
        auth = "oauth"
        enabled = false
    "#;
    assert!(Config::parse(valid).is_ok());
    // A default no file links is dropped when the catalogs are linked; a non-name is refused.
    assert!(
        Config::parse(&valid.replace(
            "default_profile = \"local\"",
            "default_profile = \"two words\""
        ))
        .is_err()
    );
    assert!(
        Config::parse(&valid.replace("default_model = \"code\"", "default_model = \"other\""))
            .is_err()
    );
    assert!(
        Config::parse(&valid.replace("models = [\"code\"]", "models = [\"code\", \"code\"]"))
            .is_err()
    );

    let mut env = api("https://example.invalid", AuthKind::Env);
    env.api_key_env = Some("TINY_TEAM_API_KEY".to_owned());
    assert!(env.validate().is_ok());
    env.credential_ref = Some("provider/team/key".to_owned());
    assert!(env.validate().is_err());
}

#[test]
fn writes_preserve_unrelated_toml_and_detect_stale_revisions() {
    let dir = scratch();
    let path = dir.path().join("config.toml");
    fs::write(
        &path,
        "# Preserve comment\nfont_size = 15\nfuture = 'value'\n\n[agent]\ncommand = 'legacy'\n\n[agent.profiles.local]\nkind = 'api'\nwire = 'openai-chat'\nbase_url = 'http://127.0.0.1:8080'\nfuture_profile_key = 'survives'\n\n[plugins.custom]\nmode = 'on'\n",
    ).unwrap();
    let mut settings = PersonalSettings::load(dir.path()).unwrap();
    let mut stale = PersonalSettings::load(dir.path()).unwrap();
    let profile = api("http://127.0.0.1:8080", AuthKind::None);
    settings.save_profile("local", &profile, true).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    for unrelated in [
        "# Preserve comment",
        "future = 'value'",
        "command = 'legacy'",
        "future_profile_key = 'survives'",
        "mode = 'on'",
    ] {
        assert!(saved.contains(unrelated), "{saved}");
    }
    assert_eq!(
        settings.config.agent.default_profile.as_deref(),
        Some("local")
    );
    assert_eq!(settings.config.agent.profiles["local"], profile);
    assert!(
        stale
            .remove_profile("local")
            .unwrap_err()
            .to_string()
            .contains("changed")
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);

    settings.save_profile("local", &profile, false).unwrap();
    assert!(settings.config.agent.default_profile.is_none());
    settings.remove_profile("local").unwrap();
    assert_eq!(settings.config.agent.command.as_deref(), Some("legacy"));
}

#[test]
fn writes_support_inline_personal_tables() {
    let dir = scratch();
    let path = dir.path().join("config.toml");
    fs::write(
        &path,
        "mcp = { servers = { test = { command = 'echo', custom = 'keep' } } }\n",
    )
    .unwrap();
    let mut settings = PersonalSettings::load(dir.path()).unwrap();
    let server = settings.config.mcp.servers["test"].clone();
    settings.save_server("test", &server).unwrap();
    assert_eq!(settings.config.mcp.servers["test"].enabled, Some(false));
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("custom = 'keep'")
    );
}

#[test]
fn process_credentials_require_the_committed_personal_binding() {
    let dir = scratch();
    let mut settings = PersonalSettings::load(dir.path()).unwrap();
    let mut profile = api("https://example.invalid/v1", AuthKind::Env);
    profile.api_key_env = Some("PATH".to_owned());
    settings.save_profile("team", &profile, true).unwrap();

    assert_eq!(
        settings.profile_credential_state("team"),
        CredentialState::Present
    );
    assert_eq!(
        settings.resolve_profile_secret("team", &profile).unwrap(),
        std::env::var("PATH").ok()
    );
    fs::create_dir(dir.path().join("workspace")).unwrap();
    fs::write(dir.path().join("workspace/.env"), "PATH=untrusted").unwrap();
    let mut substituted = profile.clone();
    substituted.base_url = Some("https://other.example.invalid/v1".to_owned());
    assert!(
        settings
            .resolve_profile_secret("team", &substituted)
            .is_err()
    );

    let mut other_window = PersonalSettings::load(dir.path()).unwrap();
    other_window.remove_profile("team").unwrap();
    assert!(settings.resolve_profile_secret("team", &profile).is_err());
}

#[test]
fn an_edited_or_replaced_mcp_executable_requires_approval() {
    let dir = scratch();
    let path = dir.path().join("mcp-executable");
    fs::write(&path, "approved program").unwrap();
    let mut settings = PersonalSettings::load(dir.path()).unwrap();
    let server = McpServerSpec {
        command: path.to_str().unwrap().to_owned(),
        args: vec!["approved argument".to_owned()],
        enabled: Some(true),
        ..McpServerSpec::default()
    };
    settings.save_server("local", &server).unwrap();
    let mut approved = settings.config.mcp.servers["local"].clone();
    assert_eq!(
        settings.approved_stdio("local", &approved).unwrap(),
        path.canonicalize().unwrap()
    );

    fs::write(&path, "replacement program").unwrap();
    assert!(
        settings
            .approved_stdio("local", &approved)
            .unwrap_err()
            .to_string()
            .contains("changed")
    );
    approved.args.push("new argument".to_owned());
    settings.save_server("local", &approved).unwrap();
    let disabled = &settings.config.mcp.servers["local"];
    assert_eq!(disabled.enabled, Some(false));
    assert!(settings.approved_stdio("local", disabled).is_err());
}

#[test]
fn saving_the_same_stdio_definition_preserves_only_a_current_approval() {
    let dir = scratch();
    let program = dir.path().join("server");
    fs::write(&program, "original").unwrap();
    let mut settings = PersonalSettings::load(dir.path()).unwrap();
    let mut input = McpServerSpec {
        command: program.to_str().unwrap().to_owned(),
        enabled: Some(true),
        ..McpServerSpec::default()
    };
    settings.save_server("local", &input).unwrap();
    let original = settings.config.mcp.servers["local"].clone();
    assert!(original.approved_executable.is_some());
    settings.save_server("local", &input).unwrap();
    assert_eq!(settings.config.mcp.servers["local"], original);

    input.enabled = Some(false);
    settings.save_server("local", &input).unwrap();
    let disabled = &settings.config.mcp.servers["local"];
    assert_eq!(disabled.approved_executable, original.approved_executable);
    assert!(settings.approved_stdio("local", disabled).is_err());
    input.enabled = Some(true);
    settings.save_server("local", &input).unwrap();
    assert_eq!(settings.config.mcp.servers["local"], original);

    fs::write(&program, "replaced").unwrap();
    settings.save_server("local", &input).unwrap();
    assert_eq!(settings.config.mcp.servers["local"].enabled, Some(false));
    settings.save_server("local", &input).unwrap();
    let renewed = &settings.config.mcp.servers["local"];
    assert_eq!(renewed.enabled, Some(true));
    assert_ne!(renewed.approved_executable, original.approved_executable);

    input.args.push("different".into());
    settings.save_server("local", &input).unwrap();
    assert_eq!(settings.config.mcp.servers["local"].enabled, Some(false));
}

#[test]
fn parse_errors_and_debug_dont_report_mcp_legacy_values() {
    let secret = "TEST_LEGACY_SECRET";
    let broken = format!("[mcp.servers.test]\ncommand = 'echo'\ntransport = '{secret}'");
    assert!(
        !Config::parse(&broken)
            .unwrap_err()
            .to_string()
            .contains(secret)
    );
    let typed = format!(
        "[mcp.servers.test]\ncommand = 'echo'\nargs = ['{secret}']\n[mcp.servers.test.env]\nRAW = '{secret}'"
    );
    let config = Config::parse(&typed).unwrap().0;
    assert!(!format!("{config:?}").contains(secret));
}

#[test]
fn manual_api_profiles_name_the_missing_field() {
    let mut profile = api("https://example.invalid/v1", AuthKind::Env);
    let err = profile.validate().unwrap_err().to_string();
    assert!(err.contains("environment variable"), "{err}");
    profile.api_key_env = Some("1BAD".into());
    let err = profile.validate().unwrap_err().to_string();
    assert!(err.contains("environment variable"), "{err}");
    profile.api_key_env = Some("FIXTURE_KEY".into());
    profile.validate().unwrap();
    profile.base_url = None;
    let err = profile.validate().unwrap_err().to_string();
    assert!(err.contains("base URL"), "{err}");
    for wire in ApiWire::ALL {
        let mut keyed = api("https://example.invalid/v1", AuthKind::Keychain);
        keyed.wire = Some(wire);
        keyed.validate().unwrap();
        // Every dialect keeps the remote rules: HTTPS with a key, plain HTTP only unauthenticated
        // on a loopback IP.
        keyed.base_url = Some("http://example.invalid/v1".into());
        assert!(keyed.validate().is_err());
        let mut local = api("http://127.0.0.1:8080/v1", AuthKind::None);
        local.wire = Some(wire);
        local.validate().unwrap();
    }
}
