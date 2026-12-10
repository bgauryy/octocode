//! The Pi model source and hand-made API providers, end to end through the settings worker
//! and the painted page.
use std::path::Path;

use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
use tiny_core::config::{
    AgentKind, AgentProfile, ApiWire, AuthKind, PersonalSettings, PiModelsSource,
};

use super::{App, Form, Section, SettingsEditor, Tab, operations::Change, pi_import};

fn scratch() -> tempfile::TempDir {
    let parent = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-pi-ui");
    std::fs::create_dir_all(&parent).unwrap();
    tempfile::tempdir_in(parent).unwrap()
}

fn models_json(path: &Path) {
    std::fs::write(
        path,
        r#"{"providers":{
            "local":{"baseUrl":"http://127.0.0.1:1/v1","api":"openai-completions",
                     "models":[{"id":"small"},{"id":"large"}]},
            "bare":{"baseUrl":"https://example.invalid","api":"openai-completions"}}}"#,
    )
    .unwrap();
}

/// A settings home whose Pi source is `source`, written as `[agent.pi_models]`.
fn home_with(dir: &Path, source: &PiModelsSource) -> Box<SettingsEditor> {
    let path = source.path.as_ref().map_or_else(String::new, |path| {
        format!("path = {}\n", serde_json::json!(path.to_str().unwrap()))
    });
    std::fs::write(
        dir.join("config.toml"),
        format!("[agent.pi_models]\nenabled = {}\n{path}", source.enabled),
    )
    .unwrap();
    let mut app = App::for_test(dir.into(), dir.into(), true);
    app.open_settings(None);
    let Tab::Settings(mut editor) = app.tabs.remove(0) else {
        unreachable!("Settings opens its own tab")
    };
    editor.settings = editor.pending.take().unwrap().recv().unwrap().settings;
    editor.section = Section::Api;
    editor
}

/// Paints a frame, then one more for each list of input events, and returns each text of the
/// last with its center.
pub(super) fn frame(
    editor: &mut SettingsEditor,
    home: &Path,
    passes: Vec<Vec<Event>>,
) -> Vec<(String, egui::Pos2)> {
    let ctx = tiny_ui::typeface::test_context();
    let mut texts = Vec::new();
    for events in std::iter::once(Vec::new()).chain(passes) {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(980., 1400.))),
                events,
                ..Default::default()
            },
            |ui| {
                editor.show(ui, false, home);
            },
        );
        output.textures_delta.clear();
        texts = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.job.text.clone(),
                    text.visual_bounding_rect().center(),
                )),
                _ => None,
            })
            .collect();
    }
    texts
}

pub(super) fn shows(texts: &[(String, egui::Pos2)], part: &str) -> bool {
    texts.iter().any(|(text, _)| text.contains(part))
}

/// A click at `at`, one event per frame as a person gives it.
pub(super) fn click(at: egui::Pos2) -> Vec<Vec<Event>> {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    vec![
        vec![Event::PointerMoved(at)],
        vec![button(true)],
        vec![button(false)],
    ]
}

#[test]
fn the_api_page_says_what_the_pi_source_found() {
    let dir = scratch();
    let file = dir.path().join("models.json");
    let source = PiModelsSource {
        enabled: true,
        path: Some(file.clone()),
    };
    let mut editor = home_with(dir.path(), &source);
    let texts = frame(&mut editor, dir.path(), Vec::new());
    assert!(shows(&texts, "Could not open Pi models.json"), "{texts:?}");
    models_json(&file);
    let mut editor = home_with(dir.path(), &source);
    let texts = frame(&mut editor, dir.path(), Vec::new());
    assert!(
        shows(&texts, "Found") && shows(&texts, "2 providers, 2 models · 1 skipped"),
        "{texts:?}"
    );
    std::fs::write(&file, "{").unwrap();
    let mut editor = home_with(dir.path(), &source);
    let texts = frame(&mut editor, dir.path(), Vec::new());
    assert!(shows(&texts, "Invalid Pi models.json"), "{texts:?}");
    let off = PiModelsSource {
        enabled: false,
        ..source
    };
    let mut editor = home_with(dir.path(), &off);
    let texts = frame(&mut editor, dir.path(), Vec::new());
    assert!(shows(&texts, "Pi models are off"), "{texts:?}");
}

/// The Pi source as a fresh test home has it: off, so nothing reads this machine's Pi folder.
const OFF: PiModelsSource = PiModelsSource {
    enabled: false,
    path: None,
};

/// Runs `change` on the settings worker and lets the next frame take its reply.
fn deliver(editor: &mut SettingsEditor, home: &Path, change: Change) -> Vec<(String, egui::Pos2)> {
    editor.work(&tiny_ui::typeface::test_context(), change);
    let reply = editor.pending.take().unwrap().recv().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(reply).unwrap();
    editor.pending = Some(rx);
    frame(editor, home, Vec::new())
}

#[test]
fn a_file_chosen_in_the_dialog_is_saved_at_once_and_reported() {
    let dir = scratch();
    let pi = dir.path().join("pi-agent");
    std::fs::create_dir_all(&pi).unwrap();
    models_json(&pi.join("models.json"));
    let mut editor = home_with(dir.path(), &OFF);
    editor.pi_import = Some(pi_import::ImportView::new(&OFF));
    // What Browse… hands over once the dialog closes: here Pi's folder, which stands for the
    // models.json inside it.
    let texts = deliver(&mut editor, dir.path(), Change::PiPicked(pi.clone()));
    let picked = pi.join("models.json");
    let settings = PersonalSettings::load(dir.path()).unwrap();
    assert_eq!(
        settings.config.agent.pi_models,
        PiModelsSource {
            enabled: true,
            path: Some(picked)
        }
    );
    assert!(settings.is_pi_profile("pi-local"));
    assert_eq!(
        settings.config.agent.profiles["pi-local"].models,
        ["small", "large"]
    );
    assert!(shows(&texts, "Found"), "{texts:?}");
    assert!(shows(&texts, "Pi model source saved"), "{texts:?}");
    // The field now holds the saved source: Save has nothing left to do.
    let save = texts
        .iter()
        .find(|(text, _)| text == "Save model source")
        .expect("Save model source button")
        .1;
    frame(&mut editor, dir.path(), click(save));
    assert!(editor.pending.is_none());
    let add = frame(&mut editor, dir.path(), Vec::new())
        .into_iter()
        .find(|(text, _)| text == "Add API Provider")
        .expect("manual provider button in the Pi view")
        .1;
    frame(&mut editor, dir.path(), click(add));
    assert!(editor.pi_import.is_none());
    // A new API provider goes to tinyeditor's models.json.
    assert!(matches!(&editor.form, Some(Form::Catalog(_))));
}

#[test]
fn a_typed_path_still_saves_with_the_button() {
    let dir = scratch();
    let file = dir.path().join("typed.json");
    models_json(&file);
    let mut editor = home_with(dir.path(), &OFF);
    let mut view = pi_import::ImportView::new(&OFF);
    view.apply(pi_import::Outcome::Picked(file.clone()));
    editor.pi_import = Some(view);
    let texts = frame(&mut editor, dir.path(), Vec::new());
    let save = texts
        .iter()
        .find(|(text, _)| text == "Save model source")
        .unwrap()
        .1;
    frame(&mut editor, dir.path(), click(save));
    let reply = editor.pending.take().expect("save runs").recv().unwrap();
    assert!(reply.close_form, "{}", reply.status);
    let settings = PersonalSettings::load(dir.path()).unwrap();
    assert_eq!(settings.config.agent.pi_models.path, Some(file));
}

#[test]
fn a_relative_path_is_refused_whether_typed_or_picked() {
    let dir = scratch();
    let mut editor = home_with(dir.path(), &OFF);
    let before = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
    let mut view = pi_import::ImportView::new(&OFF);
    view.apply(pi_import::Outcome::Picked("relative/models.json".into()));
    editor.pi_import = Some(view);
    let texts = frame(&mut editor, dir.path(), Vec::new());
    assert!(shows(&texts, "absolute path"), "{texts:?}");
    let save = texts
        .iter()
        .find(|(text, _)| text == "Save model source")
        .unwrap()
        .1;
    frame(&mut editor, dir.path(), click(save));
    assert!(editor.pending.is_none());
    let texts = deliver(
        &mut editor,
        dir.path(),
        Change::PiPicked("relative/models.json".into()),
    );
    assert!(shows(&texts, "absolute path"), "{texts:?}");
    assert!(shows(&texts, "must be absolute"), "{texts:?}");
    let after = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
    assert_eq!(after, before);
}

#[test]
fn hand_made_providers_save_for_each_dialect_and_list_as_profiles() {
    let dir = scratch();
    let mut editor = home_with(
        dir.path(),
        &PiModelsSource {
            enabled: false,
            path: None,
        },
    );
    let cases = [
        (
            "openai",
            ApiWire::OpenAiChat,
            AuthKind::Env,
            Some("FIXTURE_KEY"),
            "https://api.example.invalid/v1",
        ),
        (
            "claude",
            ApiWire::AnthropicMessages,
            AuthKind::Keychain,
            None,
            "https://api.example.invalid",
        ),
        (
            "gemini",
            ApiWire::GeminiGenerateContent,
            AuthKind::Keychain,
            None,
            "https://gen.example.invalid/v1beta",
        ),
        (
            "local",
            ApiWire::OpenAiChat,
            AuthKind::None,
            None,
            "http://127.0.0.1:11434/v1",
        ),
    ];
    for (at, (id, wire, auth, var, url)) in cases.into_iter().enumerate() {
        let spec = AgentProfile {
            kind: AgentKind::Api,
            wire: Some(wire),
            auth,
            api_key_env: var.map(str::to_owned),
            base_url: Some(url.into()),
            models: vec!["chat".into()],
            default_model: Some("chat".into()),
            ..AgentProfile::default()
        };
        let reply = Change::Profile(id.into(), spec.clone(), at == 0, true)
            .run(dir.path(), editor.settings.take());
        assert!(reply.close_form, "{id}: {}", reply.status);
        editor.settings = reply.settings;
        assert_eq!(
            editor.settings.as_ref().unwrap().config.agent.profiles[id],
            spec
        );
    }
    let reload = PersonalSettings::load(dir.path()).unwrap();
    assert_eq!(
        reload.config.agent.default_profile.as_deref(),
        Some("openai")
    );
    let texts = frame(&mut editor, dir.path(), Vec::new());
    for id in ["openai", "claude", "gemini", "local"] {
        assert!(shows(&texts, id), "{id} in {texts:?}");
    }
    let missing = AgentProfile {
        api_key_env: None,
        ..reload.config.agent.profiles["openai"].clone()
    };
    let refused = Change::Profile("blank".into(), missing, false, true)
        .run(dir.path(), editor.settings.take());
    assert!(!refused.close_form);
    assert!(
        refused.status.contains("environment variable"),
        "{}",
        refused.status
    );
}

#[test]
fn open_api_settings_leads_with_the_two_ways_to_get_a_provider() {
    let dir = scratch();
    std::fs::write(
        dir.path().join("config.toml"),
        "[agent.pi_models]\nenabled = false\n",
    )
    .unwrap();
    let mut app = App::for_test(dir.path().into(), dir.path().into(), true);
    app.open_api_settings();
    let Some(Tab::Settings(editor)) = app.tabs.get_mut(app.active_tab) else {
        unreachable!("Settings opens its own tab")
    };
    assert!(matches!(editor.section, Section::Api));
    editor.settings = editor.pending.take().unwrap().recv().unwrap().settings;
    let texts = frame(editor, dir.path(), Vec::new());
    let y = |label: &str| {
        texts
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("{label} in {texts:?}"))
            .1
            .y
    };
    assert!(shows(&texts, "No API provider yet"), "{texts:?}");
    assert!(y("Add API Provider") < y("Pi models.json…"));
    assert!(y("Pi models.json…") < y("Review workspace providers…"));
}
