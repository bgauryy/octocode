use std::fs;

use serde_json::{Value, json};

use super::*;
use crate::{ApiWire, ConfigFile};

fn scratch() -> tempfile::TempDir {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-pi-source-tests");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn provider(key: &str) -> Value {
    json!({"baseUrl":"https://example.invalid", "api":"anthropic-messages", "apiKey":key,
           "models":[{"id":"model-a","reasoning":true,"compat":{"forceAdaptiveThinking":true}},
                     {"id":"model-b","reasoning":false,"compat":{"forceAdaptiveThinking":true}}]})
}

fn write_source(path: &Path, providers: &Value) {
    fs::write(path, json!({"providers":providers}).to_string()).unwrap();
}

fn bind(home: &Path, path: &Path) -> PersonalSettings {
    let source = PiModelsSource {
        enabled: true,
        path: Some(path.into()),
    };
    fs::write(
        home.join("config.toml"),
        format!("[agent.pi_models]\n{}", toml::to_string(&source).unwrap()),
    )
    .unwrap();
    PersonalSettings::load(home).unwrap()
}

#[test]
fn readonly_source_reuses_rotated_key_without_exporting_it() {
    let dir = scratch();
    let source = dir.path().join("pi.json");
    write_source(&source, &json!({"gateway":provider("fixture-first")}));
    let mut settings = bind(dir.path(), &source);
    let profile = settings.config.agent.profiles["pi-gateway"].clone();
    assert!(settings.is_pi_profile("pi-gateway"));
    assert_eq!(profile.auth, AuthKind::PiFile);
    assert_eq!(profile.models, ["model-a"]);
    assert!(profile.adaptive_thinking);
    assert!(!settings.config.agent.profiles["pi-gateway-2"].adaptive_thinking);
    let exported = serde_json::to_string(&profile).unwrap();
    assert!(exported.contains("pi-file"));
    assert!(!exported.contains("fixture-first"));
    assert!(serde_json::from_str::<crate::AgentProfile>(&exported).is_err());
    settings.set_default_profile("pi-gateway").unwrap();
    let text = fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert!(!text.contains("fixture-first") && !text.contains("profiles"));
    assert_eq!(
        settings
            .resolve_profile_secret("pi-gateway", &profile)
            .unwrap()
            .as_deref(),
        Some("fixture-first")
    );
    write_source(&source, &json!({"gateway":provider("fixture-rotated")}));
    assert_eq!(
        settings
            .resolve_profile_secret("pi-gateway", &profile)
            .unwrap()
            .as_deref(),
        Some("fixture-rotated")
    );
    assert!(
        settings
            .save_profile("pi-gateway", &profile, false)
            .is_err()
    );
    assert!(settings.remove_profile_secret("pi-gateway").is_err());
    assert_eq!(
        fs::read_to_string(dir.path().join("config.toml")).unwrap(),
        text
    );
    let other = dir.path().join("alternate.json");
    fs::copy(&source, &other).unwrap();
    settings
        .set_pi_models(&PiModelsSource {
            enabled: true,
            path: Some(other),
        })
        .unwrap();
    assert!(
        settings
            .resolve_profile_secret("pi-gateway", &profile)
            .is_err()
    );
}

#[test]
fn native_profiles_shadow_linked_profiles_and_manual_import_replaces_only_the_link() {
    let dir = scratch();
    let source = dir.path().join("pi.json");
    write_source(&source, &json!({"a":provider("fixture-key")}));
    let mut settings = bind(dir.path(), &source);
    let preview = settings.preview_pi_import(&source).unwrap();
    settings.apply_pi_import(preview).unwrap();
    assert!(!settings.is_pi_profile("pi-a"));
    let native = &settings.config.agent.profiles["pi-a"];
    assert_eq!(native.auth, AuthKind::Keychain);
    assert!(native.pi_source_id.is_none());
    assert!(settings.resolve_profile_secret("pi-a", native).is_err());
    let text = fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert!(!text.contains("fixture-key") && !text.contains("pi_source_id"));
    assert!(text.contains("adaptive_thinking"));
}

#[test]
fn watcher_refreshes_on_create_change_and_remove_and_settings_survive_invalid_pi() {
    let dir = scratch();
    let source = dir.path().join("new.json");
    let mut settings = bind(dir.path(), &source);
    assert!(settings.pi_source_error.is_some());
    let mut file = ConfigFile::new(dir.path());
    assert!(file.poll().unwrap().unwrap().0.agent.profiles.is_empty());
    assert!(file.poll().is_none());
    write_source(
        &source,
        &json!({"local":{"baseUrl":"http://127.0.0.1:11434/v1","api":"openai-completions","models":[{"id":"local"}]}}),
    );
    let config = file.poll().unwrap().unwrap().0;
    let local = &config.agent.profiles["pi-local"];
    assert_eq!(local.wire, Some(ApiWire::OpenAiChat));
    assert_eq!(local.auth, AuthKind::None);
    settings = PersonalSettings::load(dir.path()).unwrap();
    settings.set_default_profile("pi-local").unwrap();
    fs::write(&source, "{\"private-value\":}").unwrap();
    let invalid = PersonalSettings::load(dir.path()).unwrap();
    assert!(!invalid.pi_source_error.unwrap().contains("private-value"));
    assert!(file.poll().unwrap().unwrap().0.agent.profiles.is_empty());
    fs::remove_file(&source).unwrap();
    assert!(
        file.poll()
            .unwrap()
            .unwrap()
            .0
            .agent
            .default_profile
            .is_none()
    );
    let mut missing = PersonalSettings::load(dir.path()).unwrap();
    missing
        .set_pi_models(&PiModelsSource {
            enabled: false,
            path: Some(source.clone()),
        })
        .unwrap();
    write_source(&source, &json!({"hidden":provider("never-selected")}));
    assert!(file.poll().unwrap().unwrap().0.agent.profiles.is_empty());
    assert!(file.poll().is_none());
    assert!(
        missing
            .set_pi_models(&PiModelsSource {
                enabled: true,
                path: Some("relative.json".into())
            })
            .is_err()
    );
}

#[test]
fn linkage_rejects_commands_oauth_and_cross_origin_key_reuse() {
    let dir = scratch();
    let source = dir.path().join("models.json");
    let mut cross = provider("fixture-key");
    cross["models"][0]["baseUrl"] = json!("https://different.invalid");
    write_source(
        &source,
        &json!({"cross":cross,"cmd":provider("!whoami"),"oauth":provider("sk-ant-oat01-test")}),
    );
    let settings = bind(dir.path(), &source);
    for id in ["pi-cross", "pi-cmd", "pi-oauth"] {
        let p = &settings.config.agent.profiles[id];
        assert_eq!(p.auth, AuthKind::Keychain);
        assert!(settings.resolve_profile_secret(id, p).is_err());
    }
}

#[test]
fn default_source_follows_pi_agent_dir_then_the_home_folder() {
    let source = PiModelsSource::default();
    let home = PathBuf::from("/home/fixture");
    let standard = home.join(".pi/agent/models.json");
    assert_eq!(
        source.resolve(None, Some(home.clone())),
        Some(standard.clone())
    );
    assert_eq!(
        source.resolve(Some("".into()), Some(home.clone())),
        Some(standard)
    );
    assert_eq!(
        source.resolve(Some("/opt/pi".into()), Some(home.clone())),
        Some(PathBuf::from("/opt/pi/models.json"))
    );
    assert_eq!(
        source.resolve(Some("~/pi".into()), Some(home.clone())),
        Some(home.join("pi/models.json"))
    );
    assert_eq!(
        source.resolve(Some("relative".into()), Some(home.clone())),
        None
    );
    let chosen = PiModelsSource {
        enabled: true,
        path: Some("~/chosen.json".into()),
    };
    assert_eq!(
        chosen.resolve(Some("/opt/pi".into()), Some(home.clone())),
        Some(home.join("chosen.json"))
    );
    let off = PiModelsSource {
        enabled: false,
        ..chosen
    };
    assert_eq!(off.resolve(None, Some(home)), None);
}

#[test]
fn default_location_reports_what_it_linked_and_stays_quiet_while_missing() {
    let dir = scratch();
    let path = dir.path().join("models.json");
    let mut config = Config::default();
    let missing = Projection::apply_at(&mut config, None, Some(path.clone()));
    assert!(missing.error.is_none());
    assert_eq!(
        missing.status,
        PiSourceStatus {
            path: Some(path.clone()),
            ..PiSourceStatus::default()
        }
    );
    write_source(
        &path,
        &json!({"gateway":provider("fixture-key"),
                "bare":{"baseUrl":"https://example.invalid","api":"openai-completions"}}),
    );
    let mut config = Config::default();
    let found = Projection::apply_at(&mut config, None, Some(path.clone()));
    assert!(found.error.is_none(), "{:?}", found.error);
    assert!(found.status.found);
    assert_eq!(found.status.providers, 2);
    assert_eq!(found.status.models, 2);
    assert_eq!(found.status.skipped, 1);
    assert!(config.agent.profiles.contains_key("pi-gateway"));
    fs::write(&path, "{").unwrap();
    let mut config = Config::default();
    let broken = Projection::apply_at(&mut config, None, Some(path.clone()));
    assert!(broken.error.unwrap().contains("Invalid Pi models.json"));
    assert!(!broken.status.found);
    assert_eq!(broken.status.path, Some(path));
    assert!(config.agent.profiles.is_empty());
}

#[test]
fn settings_carry_the_status_of_the_chosen_file() {
    let dir = scratch();
    let source = dir.path().join("chosen.json");
    write_source(&source, &json!({"gateway":provider("fixture-key")}));
    let settings = bind(dir.path(), &source);
    assert!(settings.pi_source_error.is_none());
    assert_eq!(settings.pi_source.path.as_deref(), Some(source.as_path()));
    assert!(settings.pi_source.found);
    assert_eq!(settings.pi_source.providers, 1);
}

/// The watcher finds Pi's default file in the folders it is given, and with none it links
/// nothing, whatever this machine holds.
#[test]
fn the_watcher_looks_for_pi_only_in_the_folders_it_is_given() {
    let dir = scratch();
    let pi_home = dir.path().join("person");
    fs::create_dir_all(pi_home.join(".pi/agent")).unwrap();
    write_source(
        &pi_home.join(".pi/agent/models.json"),
        &json!({"local":{"baseUrl":"http://127.0.0.1:11434/v1","api":"openai-completions","models":[{"id":"local"}]}}),
    );
    let folders = crate::PiFolders {
        pi_dir: None,
        home: Some(pi_home),
    };
    let mut found = ConfigFile::with_pi_folders(dir.path(), folders);
    let config = found.poll().unwrap().unwrap().0;
    assert!(config.agent.profiles.contains_key("pi-local"));
    let mut none = ConfigFile::with_pi_folders(dir.path(), crate::PiFolders::none());
    assert!(none.poll().unwrap().unwrap().0.agent.profiles.is_empty());
}
