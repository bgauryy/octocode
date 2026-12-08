use super::{App, Form, Section, SettingsEditor, Tab, operations::Change};
use crate::app::Action;
use tiny_config::{AgentKind, AgentProfile, ApiWire, AuthKind, PersonalSettings};

#[test]
fn settings_menu_and_profile_gear_share_the_tab_without_connecting() {
    let home = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut snapshot = PersonalSettings::load(home.path()).unwrap();
    let definition = AgentProfile {
        kind: AgentKind::Api,
        auth: AuthKind::None,
        wire: Some(ApiWire::OpenAiChat),
        base_url: Some("http://127.0.0.1:1/v1".into()),
        ..Default::default()
    };
    snapshot.save_profile("fixture", &definition, true).unwrap();
    let mut app = App::for_test(home.path().into(), folder.path().into(), false);
    app.agent.acp.draft = "unsent".into();
    app.actions.extend([
        Action::OpenSettings,
        Action::ProfileSettings("fixture".into()),
    ]);
    app.run_actions();
    assert_eq!(app.tabs.len(), 1);
    let Tab::Settings(editor) = &mut app.tabs[0] else {
        unreachable!("Settings opens its own tab")
    };
    let reply = editor.pending.take().unwrap().recv().unwrap();
    editor.settings = reply.settings;
    SettingsEditor::update(editor);
    assert!(matches!(editor.section, Section::Api));
    assert!(
        matches!(&editor.form, Some(Form::Profile { id, spec, .. }) if id == "fixture" && spec == &definition)
    );
    assert!(app.agent.acp.client.is_none());
    assert!(app.restricted);
    assert_eq!(app.agent.acp.draft, "unsent");
}

#[test]
fn new_profile_form_cannot_overwrite_an_existing_name() {
    let home = tempfile::tempdir().unwrap();
    let first = AgentProfile {
        kind: AgentKind::Terminal,
        program: Some("claude".into()),
        auth: AuthKind::External,
        ..Default::default()
    };
    let mut settings = PersonalSettings::load(home.path()).unwrap();
    settings.save_profile("cli", &first, true).unwrap();
    let second = AgentProfile {
        program: Some("different".into()),
        ..first.clone()
    };
    let reply = Change::Profile("cli".into(), second, true, true).run(home.path(), Some(settings));
    assert!(!reply.close_form);
    assert!(reply.status.contains("already exists"));
    assert_eq!(
        PersonalSettings::load(home.path())
            .unwrap()
            .config
            .agent
            .profiles["cli"],
        first
    );
}

#[test]
fn pi_preview_writes_only_after_the_import_action() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-pi-import-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let home = tempfile::tempdir_in(scratch).unwrap();
    let file = home.path().join("models.json");
    std::fs::write(
        &file,
        r#"{"providers":{"fixture":{"baseUrl":"http://127.0.0.1:1/v1","api":"openai-completions","models":[{"id":"local"}]}}}"#,
    ).unwrap();
    let settings = PersonalSettings::load(home.path()).unwrap();
    let preview = Change::PreviewPi(file).run(home.path(), Some(settings));
    assert!(!preview.close_form);
    assert!(!home.path().join("config.toml").exists());
    let Some(super::pi_import::Outcome::Preview(plan)) = preview.pi_import else {
        unreachable!("The import preview contains the compatible profiles");
    };
    assert_eq!(plan.report().profiles[0].id, "pi-fixture");
    let committed = Change::ImportPi(plan).run(home.path(), preview.settings);
    assert!(committed.close_form);
    assert!(matches!(
        committed.pi_import,
        Some(super::pi_import::Outcome::Imported(_))
    ));
    let settings = PersonalSettings::load(home.path()).unwrap();
    assert_eq!(
        settings.config.agent.profiles["pi-fixture"].models,
        ["local"]
    );
    assert!(settings.config.agent.default_profile.is_none());
}

#[test]
fn compact_section_chooser_keeps_the_clicked_section_on_the_next_frame() {
    use egui::{Event, Modifiers, PointerButton, RawInput, Rect, ViewportCommand, pos2, vec2};
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-app-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let home = tempfile::tempdir_in(scratch).unwrap();
    let mut app = App::for_test(home.path().into(), home.path().into(), true);
    app.open_settings(None);
    let Tab::Settings(editor) = &mut app.tabs[0] else {
        unreachable!("Settings tab")
    };
    editor.settings = editor.pending.take().unwrap().recv().unwrap().settings;
    let ctx = crate::look::typeface::test_context();
    let mut frame = |events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(380., 600.))),
            events,
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            assert!(editor.show(ui, false, home.path()).is_none());
        });
        assert!(
            output
                .viewport_output
                .values()
                .flat_map(|v| &v.commands)
                .all(|cmd| !matches!(cmd, ViewportCommand::Close))
        );
        let labels = output
            .shapes
            .iter()
            .filter_map(|shape| {
                let egui::Shape::Text(text) = &shape.shape else {
                    return None;
                };
                Some((
                    text.galley.job.text.clone(),
                    text.visual_bounding_rect().center(),
                ))
            })
            .collect::<Vec<_>>();
        output.drop_without_applying_deltas();
        labels
    };
    let _ = frame(Vec::new());
    let labels = frame(Vec::new());
    let chooser = labels
        .iter()
        .filter(|(label, _)| label == "Installed CLIs")
        .min_by(|a, b| a.1.y.total_cmp(&b.1.y))
        .expect("painted chooser")
        .1;
    let pointer = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for event in [
        Event::PointerMoved(chooser),
        pointer(chooser, true),
        pointer(chooser, false),
    ] {
        frame(vec![event]);
    }
    frame(Vec::new());
    let items = frame(Vec::new());
    let selected = items
        .iter()
        .find(|(label, _)| label == "MCP Servers")
        .expect("painted MCP Servers menu row")
        .1;
    for event in [
        Event::PointerMoved(selected),
        pointer(selected, true),
        pointer(selected, false),
    ] {
        frame(vec![event]);
    }
    let page = frame(Vec::new());
    assert!(
        page.iter()
            .any(|(label, _)| label == "Tool servers that agent profiles may use.")
    );
    assert!(
        !page.iter().any(|(label, _)| label == "Credentials"),
        "menu should be closed"
    );
    assert_eq!(editor.section.name(), "MCP Servers");
}

#[test]
fn changing_sections_preserves_the_existing_form_draft() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-app-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let home = tempfile::tempdir_in(scratch).unwrap();
    let mut app = App::for_test(home.path().into(), home.path().into(), false);
    app.open_settings(None);
    let Tab::Settings(editor) = &mut app.tabs[0] else {
        unreachable!()
    };
    editor.settings = editor.pending.take().unwrap().recv().unwrap().settings;
    editor.form = Some(Form::profile(
        "unsaved-cli".into(),
        AgentProfile::default(),
        false,
        false,
    ));
    editor.select_section(Section::Mcp);
    assert!(editor.form.is_none());
    editor.select_section(Section::Cli);
    editor.select_section(Section::Cli);
    assert!(matches!(&editor.form, Some(Form::Profile {id, ..}) if id == "unsaved-cli"));
    assert!(!home.path().join("config.toml").exists());
}

#[test]
fn short_settings_pane_exposes_the_primary_action_without_scrolling() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-app-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let home = tempfile::tempdir_in(scratch).unwrap();
    let mut app = App::for_test(home.path().into(), home.path().into(), true);
    app.open_settings(None);
    let Tab::Settings(editor) = &mut app.tabs[0] else {
        unreachable!()
    };
    editor.settings = editor.pending.take().unwrap().recv().unwrap().settings;
    for width in [320., 980.] {
        for (section, label) in [
            (Section::Api, "Add API Provider"),
            (Section::Cli, "Add CLI Profile"),
            (Section::Mcp, "Add MCP Server"),
        ] {
            editor.section = section;
            let ctx = crate::look::typeface::test_context();
            let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 168.));
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(area),
                    ..Default::default()
                },
                |ui| {
                    editor.show(ui, false, home.path());
                },
            );
            output.textures_delta.clear();
            assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t)
        if t.galley.job.text==label && s.clip_rect.intersect(area).contains_rect(t.visual_bounding_rect()))));
        }
    }
}

#[test]
fn a_changed_workspace_endpoint_requires_a_new_settings_review() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-pi-import-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    let temp = tempfile::tempdir_in(scratch).unwrap();
    let root = temp.path().join("project");
    let home = temp.path().join("personal");
    std::fs::create_dir_all(&root).unwrap();
    let write_proposal = |host: &str| {
        std::fs::write(
            root.join("mcp.json"),
            serde_json::json!({"tinyeditor":{"providers":{
                "team":{"api":"anthropic-messages","baseUrl":host,"models":[{"id":"team-chat"}]}
            }}})
            .to_string(),
        )
        .unwrap();
    };
    write_proposal("https://first.example/v1");
    let preview = Change::PreviewWorkspace(root.clone())
        .run(&home, Some(PersonalSettings::load(&home).unwrap()));
    let Some(super::pi_import::Outcome::Preview(plan)) = preview.pi_import else {
        panic!("Missing review");
    };
    assert_eq!(plan.report().profiles[0].auth, AuthKind::Keychain);
    assert!(!home.join("config.toml").exists());
    write_proposal("https://second.example/v1");
    let stale =
        Change::ImportWorkspace(root.clone(), plan.review_id()).run(&home, preview.settings);
    assert!(!stale.close_form);
    assert!(!home.join("config.toml").exists());
    let fresh = Change::PreviewWorkspace(root.clone()).run(&home, stale.settings);
    let Some(super::pi_import::Outcome::Preview(plan)) = fresh.pi_import else {
        panic!("Missing fresh review");
    };
    let ok = Change::ImportWorkspace(root, plan.review_id()).run(&home, fresh.settings);
    assert!(ok.close_form);
    let saved = PersonalSettings::load(&home).unwrap();
    let profile = &saved.config.agent.profiles["workspace-team"];
    assert_eq!(
        profile.base_url.as_deref(),
        Some("https://second.example/v1")
    );
    assert!(profile.credential_ref.is_none() && profile.mcp_servers.is_empty());
    assert!(saved.config.agent.default_profile.is_none());
}
