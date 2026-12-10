//! tinyeditor's own `models.json` on API Providers & Models, clicked through the painted page:
//! a provider added from a preset, and `config.toml`'s API profiles moved into the file. No
//! key is typed, so the OS keychain is never opened.
use std::path::Path;

use tiny_core::config::{ApiPreset, ApiWire, AuthKind, CatalogSource, PersonalSettings};

use super::catalog_editor::MOVE_ALL;
use super::pi_tests::{click, frame, shows};
use super::test_home::{PI_OFF, personal_home};
use super::{App, Form, Section, SettingsEditor, Tab};

/// The API page of a settings home whose `config.toml` is `config`.
fn api_page(home: &Path, config: &str) -> Box<SettingsEditor> {
    std::fs::write(home.join("config.toml"), config).unwrap();
    let mut app = App::for_test(home.into(), home.into(), true);
    app.open_settings(None);
    let Some(Tab::Settings(mut editor)) = app.tabs.pop() else {
        panic!("Settings opens its own tab")
    };
    editor.settings = editor.pending.take().unwrap().recv().unwrap().settings;
    editor.section = Section::Api;
    editor
}

fn at(texts: &[(String, egui::Pos2)], label: &str) -> egui::Pos2 {
    texts
        .iter()
        .find(|(text, _)| text == label)
        .unwrap_or_else(|| panic!("{label} in {texts:?}"))
        .1
}

/// Runs the change the last click queued and shows its reply.
fn finish(editor: &mut SettingsEditor, home: &Path) -> Vec<(String, egui::Pos2)> {
    let reply = editor
        .pending
        .as_ref()
        .expect("a change runs")
        .recv()
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(reply).unwrap();
    editor.pending = Some(rx);
    frame(editor, home, Vec::new())
}

#[test]
fn add_api_provider_writes_tinyeditors_models_json_without_a_key() {
    let home = personal_home("catalog");
    let mut editor = api_page(home.path(), PI_OFF);
    let texts = frame(&mut editor, home.path(), Vec::new());
    assert!(shows(&texts, "tinyeditor models.json"), "{texts:?}");
    frame(
        &mut editor,
        home.path(),
        click(at(&texts, "Add API Provider")),
    );
    assert!(matches!(&editor.form, Some(Form::Catalog(_))));

    let texts = frame(&mut editor, home.path(), Vec::new());
    frame(
        &mut editor,
        home.path(),
        click(at(&texts, ApiPreset::XAI.label)),
    );
    let models = editor.form.as_mut().and_then(Form::models_mut).unwrap();
    "grok-code".clone_into(models);
    let texts = frame(&mut editor, home.path(), Vec::new());
    frame(
        &mut editor,
        home.path(),
        click(at(&texts, "Save to models.json")),
    );
    let texts = finish(&mut editor, home.path());
    assert!(shows(&texts, "Saved xai to models.json"), "{texts:?}");
    assert!(editor.form.is_none(), "a saved provider closes its form");

    let text = std::fs::read_to_string(home.path().join("models.json")).unwrap();
    let file: serde_json::Value = serde_json::from_str(&text).unwrap();
    let xai = &file["providers"]["xai"];
    assert_eq!(xai["baseUrl"], ApiPreset::XAI.base_url);
    assert_eq!(xai["api"], "openai-completions");
    assert!(xai.get("apiKey").is_none(), "{text}");
    let settings = PersonalSettings::load(home.path()).unwrap();
    let profile = &settings.config.agent.profiles["xai"];
    assert_eq!(
        settings.profile_source("xai"),
        Some(CatalogSource::Tinyeditor)
    );
    assert_eq!(
        (profile.wire, profile.auth),
        (Some(ApiWire::OpenAiChat), AuthKind::Keychain)
    );
    // The list names the source, and the row opens the same form again.
    let texts = frame(&mut editor, home.path(), Vec::new());
    assert!(shows(&texts, "tinyeditor"), "{texts:?}");
}

#[test]
fn move_all_moves_config_profiles_and_keeps_the_rest() {
    let home = personal_home("catalog");
    let config = format!(
        "{PI_OFF}[agent.profiles.work]
kind = \"api\"
wire = \"openai-chat\"
base_url = \"https://llm.example.invalid/v1\"
auth = \"keychain\"
credential_ref = \"provider/work/fixture\"
models = [\"chat\"]
default_model = \"chat\"
[agent.profiles.hooked]
kind = \"api\"
wire = \"openai-chat\"
base_url = \"https://llm.example.invalid/v1\"
auth = \"keychain\"
models = [\"chat\"]
max_turn_requests = 3
"
    );
    let mut editor = api_page(home.path(), &config);
    let texts = frame(&mut editor, home.path(), Vec::new());
    frame(&mut editor, home.path(), click(at(&texts, MOVE_ALL)));
    let texts = finish(&mut editor, home.path());
    assert!(
        shows(&texts, "Moved 1 profiles to models.json"),
        "{texts:?}"
    );
    assert!(shows(&texts, "Kept hooked in config.toml"), "{texts:?}");

    let toml = std::fs::read_to_string(home.path().join("config.toml")).unwrap();
    assert!(!toml.contains("profiles.work") && toml.contains("profiles.hooked"));
    let text = std::fs::read_to_string(home.path().join("models.json")).unwrap();
    assert!(text.contains("keychain:provider/work/fixture"), "{text}");
    let settings = PersonalSettings::load(home.path()).unwrap();
    assert_eq!(
        settings.profile_source("work"),
        Some(CatalogSource::Tinyeditor)
    );
    assert_eq!(
        settings.config.agent.profiles["work"]
            .credential_ref
            .as_deref(),
        Some("provider/work/fixture")
    );
}
