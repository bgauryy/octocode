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
