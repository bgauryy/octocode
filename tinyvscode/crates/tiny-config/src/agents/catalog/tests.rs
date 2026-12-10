//! tinyeditor's own `models.json`: what it links, what it refuses, what it shadows, and the move
//! of `config.toml` profiles into it. No test opens the OS keychain: keys are checked through
//! their bindings and the vault's generation index.
use std::fs;
use std::path::Path;

use serde_json::json;

use super::*;
use crate::agents::{ApiWire, AuthKind, CatalogKey, CatalogProvider};
use crate::{ConfigFile, PiModelsSource};

fn scratch() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/catalog");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn write_own(home: &Path, providers: &Value) {
    fs::write(
        home.join(FILE),
        json!({ "providers": providers }).to_string(),
    )
    .unwrap();
}

fn gateway(key: Option<&str>) -> CatalogProvider {
    CatalogProvider {
        base_url: "https://llm.example.invalid/v1".into(),
        wire: ApiWire::OpenAiChat,
        models: vec!["chat".into(), "code".into()],
        key: key.map_or(CatalogKey::Keychain, |name| CatalogKey::Env(name.into())),
    }
}

#[test]
fn model_windows_are_scoped_to_the_catalog_model() {
    let dir = scratch();
    write_own(
        dir.path(),
        &json!({"work":{"baseUrl":"https://example.invalid/v1",
        "api":"openai-completions","apiKey":"env:WORK_KEY","models":[
            {"id":"long","contextWindow":200_000},{"id":"short","contextWindow":4096},
            {"id":"missing"},{"id":"zero","contextWindow":0}]}}),
    );
    let settings = PersonalSettings::load(dir.path()).unwrap();
    let limits = &settings.config.agent.profiles["work"].model_windows;
    assert_eq!(limits.len(), 2);
    assert_eq!(limits["long"], 200_000);
    assert_eq!(limits["short"], 4096);
}

#[test]
fn a_saved_provider_round_trips_through_the_file_without_a_key() {
    let dir = scratch();
    let mut settings = PersonalSettings::load(dir.path()).unwrap();
    settings
        .save_catalog_provider("work", &gateway(Some("WORK_KEY")), None)
        .unwrap();
    let text = fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(text.contains("\"env:WORK_KEY\""), "{text}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.path().join(FILE)).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }
    let reload = PersonalSettings::load(dir.path()).unwrap();
    assert_eq!(
        reload.catalog_provider("work"),
        Some(gateway(Some("WORK_KEY")))
    );
    let profile = &reload.config.agent.profiles["work"];
    assert_eq!(
        reload.profile_source("work"),
        Some(CatalogSource::Tinyeditor)
    );
    assert!(
        reload.is_pi_profile("work"),
        "a linked profile is read-only"
    );
    assert_eq!(
        (profile.auth, profile.default_model.as_deref()),
        (AuthKind::Env, Some("chat"))
    );
    assert!(reload.catalog.found && reload.catalog_error.is_none());
    assert_eq!((reload.catalog.providers, reload.catalog.models), (1, 2));
    assert!(!fs::read_to_string(dir.path().join("config.toml")).is_ok_and(|t| t.contains("work")));

    // Switching to the keychain without a key keeps no variable and writes no key.
    let mut settings = reload;
    settings
        .save_catalog_provider("work", &gateway(None), None)
        .unwrap();
    let text = fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(!text.contains("apiKey"), "{text}");
    assert_eq!(
        settings.config.agent.profiles["work"].auth,
        AuthKind::Keychain
    );
    // No key is only for a server on this machine.
    let keyless = CatalogProvider {
        key: CatalogKey::None,
        ..gateway(None)
    };
    assert!(
        settings
            .save_catalog_provider("work", &keyless, None)
            .is_err()
    );
    settings.remove_catalog_provider("work").unwrap();
    assert!(!settings.config.agent.profiles.contains_key("work"));
}

#[test]
fn a_literal_key_in_tinyeditors_file_is_refused_with_its_provider() {
    let dir = scratch();
    write_own(
        dir.path(),
        &json!({
            "leaky": {"baseUrl": "https://a.example.invalid/v1", "api": "openai-completions",
                      "apiKey": "sk-fixture-literal", "models": [{"id": "m"}]},
            "model-key": {"baseUrl": "https://b.example.invalid/v1", "api": "openai-completions",
                          "models": [{"id": "m", "apiKey": "env:FINE"}]},
            "fine": {"baseUrl": "https://c.example.invalid/v1", "api": "openai-completions",
                     "apiKey": "keychain:provider/fine/abc", "models": [{"id": "m"}]}
        }),
    );
    let settings = PersonalSettings::load(dir.path()).unwrap();
    let error = settings.catalog_error.clone().unwrap();
    assert!(
        error.contains("leaky") && error.contains("model-key"),
        "{error}"
    );
    assert!(
        error.contains("keychain:<ref>") && !error.contains("sk-fixture"),
        "{error}"
    );
    assert!(!settings.config.agent.profiles.contains_key("leaky"));
    assert!(!settings.config.agent.profiles.contains_key("model-key"));
    let fine = &settings.config.agent.profiles["fine"];
    assert_eq!(fine.credential_ref.as_deref(), Some("provider/fine/abc"));
    assert_eq!(settings.catalog.skipped, 2);

    // The editor never writes a literal: an invalid variable name is refused before writing.
    let mut settings = settings;
    let before = fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(
        settings
            .save_catalog_provider("x", &gateway(Some("not a name")), None)
            .is_err()
    );
    assert_eq!(fs::read_to_string(dir.path().join(FILE)).unwrap(), before);
}

#[test]
fn tinyeditors_file_comes_first_and_shadows_a_pi_provider_of_the_same_id() {
    let dir = scratch();
    let pi = dir.path().join("pi.json");
    let provider = |host: &str| {
        json!({"baseUrl": format!("http://127.0.0.1:{host}/v1"), "api": "openai-completions",
               "models": [{"id": "local"}]})
    };
    fs::write(
        &pi,
        json!({"providers": {"gw": provider("1"), "other": provider("2")}}).to_string(),
    )
    .unwrap();
    write_own(dir.path(), &json!({ "gw": provider("3") }));
    let source = PiModelsSource {
        enabled: true,
        path: Some(pi),
    };
    fs::write(
        dir.path().join("config.toml"),
        format!("[agent.pi_models]\n{}", toml::to_string(&source).unwrap()),
    )
    .unwrap();
    let settings = PersonalSettings::load(dir.path()).unwrap();
    let profiles = &settings.config.agent.profiles;
    assert_eq!(
        profiles["gw"].base_url.as_deref(),
        Some("http://127.0.0.1:3/v1")
    );
    assert!(!profiles.contains_key("pi-gw"));
    assert_eq!(
        settings.profile_source("gw"),
        Some(CatalogSource::Tinyeditor)
    );
    assert_eq!(
        settings.profile_source("pi-other"),
        Some(CatalogSource::File)
    );
    assert_eq!(settings.pi_source.shadowed, ["gw"]);
    assert_eq!(settings.pi_source.providers, 2);

    // The app's watcher links the same three sources, and sees the file change.
    let mut file = ConfigFile::new(dir.path());
    let config = file.poll().unwrap().unwrap().0;
    assert_eq!(config.agent.profiles["gw"], profiles["gw"]);
    assert!(file.poll().is_none());
    write_own(dir.path(), &json!({}));
    let config = file.poll().unwrap().unwrap().0;
    assert!(config.agent.profiles.contains_key("pi-gw"));
}

#[test]
fn moving_profiles_keeps_their_names_and_key_bindings() {
    let dir = scratch();
    fs::write(
        dir.path().join("config.toml"),
        r#"[agent]
default_profile = "work"
[agent.profiles.work]
kind = "api"
wire = "openai-chat"
base_url = "https://llm.example.invalid/v1"
auth = "keychain"
credential_ref = "provider/work/fixture"
models = ["chat", "code"]
default_model = "code"
[agent.profiles.limited]
kind = "api"
wire = "openai-chat"
base_url = "https://llm.example.invalid/v1"
auth = "env"
api_key_env = "LIMITED_KEY"
models = ["chat"]
max_turn_requests = 4
[agent.profiles.claude]
kind = "terminal"
program = "claude"
auth = "external"
"#,
    )
    .unwrap();
    let mut settings = PersonalSettings::load(dir.path()).unwrap();
    let before = settings.config.agent.profiles["work"].clone();
    let key = settings.profile_key("work", &before).unwrap().unwrap();
    // The vault's index names the key, as a stored key's generation would.
    fs::write(
        dir.path().join("credential-generations"),
        format!("{key}\n"),
    )
    .unwrap();

    let report = settings.move_profiles_to_catalog().unwrap();
    assert_eq!(report.moved, ["work"]);
    assert_eq!(report.kept.len(), 1);
    assert_eq!(report.kept[0].0, "limited");

    let toml = fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert!(!toml.contains("profiles.work") && toml.contains("profiles.limited"));
    assert!(toml.contains("default_profile = \"work\""), "{toml}");
    let text = fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(text.contains("keychain:provider/work/fixture"), "{text}");

    let moved = PersonalSettings::load(dir.path()).unwrap();
    let after = &moved.config.agent.profiles["work"];
    assert_eq!(
        moved.profile_source("work"),
        Some(CatalogSource::Tinyeditor)
    );
    assert_eq!(moved.config.agent.default_profile.as_deref(), Some("work"));
    assert_eq!(after.default_model.as_deref(), Some("code"));
    assert_eq!(moved.profile_key("work", after).unwrap(), Some(key.clone()));
    assert_eq!(moved.catalog_live_keys(), Some(vec![key.clone()]));
    // Reclaim keeps the moved key: it is live, so the keychain is never asked to remove it.
    moved.reclaim_credentials();
    let index = fs::read_to_string(dir.path().join("credential-generations")).unwrap();
    assert_eq!(index, format!("{key}\n"));

    // A second move has nothing left that models.json can hold.
    let mut moved = moved;
    assert!(moved.move_profiles_to_catalog().unwrap().moved.is_empty());
}

#[test]
fn a_file_reclaim_cannot_read_keeps_every_key() {
    let dir = scratch();
    fs::write(dir.path().join(FILE), "{\"providers\":").unwrap();
    // A default no catalog links any more is dropped, not an error.
    fs::write(
        dir.path().join("config.toml"),
        "[agent]\ndefault_profile = \"ghost\"\n",
    )
    .unwrap();
    let settings = PersonalSettings::load(dir.path()).unwrap();
    assert!(settings.config.agent.default_profile.is_none());
    assert!(settings.catalog_error.unwrap().contains("Invalid"));
    let settings = PersonalSettings::load(dir.path()).unwrap();
    assert_eq!(settings.catalog_live_keys(), None);
}

#[test]
fn only_references_count_as_keys() {
    assert!(matches!(
        key_ref("keychain:provider/a/b"),
        Some(KeyRef::Keychain(_))
    ));
    assert!(matches!(
        key_ref("env:OPENAI_API_KEY"),
        Some(KeyRef::Env(_))
    ));
    for literal in [
        "sk-live",
        "keychain:",
        "keychain:a b",
        "env:1X",
        "$OPENAI_API_KEY",
    ] {
        assert!(key_ref(literal).is_none(), "{literal}");
    }
}
