//! The provider row of a new API profile fills the dialect, base URL and name; the saved xAI
//! profile is an `OpenAI` Chat profile on `api.x.ai`.
use tiny_core::config::{ApiPreset, ApiWire, AuthKind, PersonalSettings};

use super::reasoning_tests::click;
use super::test_home::personal_home;
use super::{Form, forms::new_profile};

fn fields(form: &Form) -> (&str, Option<ApiWire>, Option<&str>) {
    let Form::Profile { id, spec, .. } = form else {
        unreachable!("a profile form")
    };
    (id, spec.wire, spec.base_url.as_deref())
}

#[test]
fn each_provider_fills_the_form_and_xai_saves_an_openai_chat_profile() {
    let home = personal_home("tiny-app-tests");
    let ctx = tiny_ui::typeface::test_context();
    ctx.enable_accesskit();
    let mut form = Form::profile(String::new(), new_profile(true), false, false);
    for preset in ApiPreset::ALL {
        click(&ctx, &mut form, preset.label);
        assert_eq!(
            fields(&form),
            (preset.id, Some(preset.wire), Some(preset.base_url))
        );
    }
    let Form::Profile { id, spec, .. } = &mut form else {
        unreachable!("a profile form")
    };
    "my-grok".clone_into(id);
    assert_eq!(spec.auth, AuthKind::Keychain, "the key stays the person's");
    assert!(spec.models.is_empty() && spec.default_model.is_none());
    click(&ctx, &mut form, ApiPreset::ANTHROPIC.label);
    click(&ctx, &mut form, ApiPreset::XAI.label);
    assert_eq!(fields(&form).0, "my-grok", "a typed name is kept");

    let change = click(&ctx, &mut form, "Save").expect("Save gives a change");
    let reply = change.run(
        home.path(),
        Some(PersonalSettings::load(home.path()).unwrap()),
    );
    assert!(reply.close_form, "{}", reply.status);
    let saved = &PersonalSettings::load(home.path())
        .unwrap()
        .config
        .agent
        .profiles["my-grok"];
    assert_eq!(saved.wire, Some(ApiWire::OpenAiChat));
    let url = tiny_core::config::canonical_endpoint(saved.base_url.as_deref().unwrap(), false);
    assert_eq!(url.unwrap().host_str(), Some("api.x.ai"));
    assert_eq!(ApiPreset::of(saved), Some(ApiPreset::XAI));
}

#[test]
fn a_saved_profile_shows_no_provider_row() {
    let ctx = tiny_ui::typeface::test_context();
    ctx.enable_accesskit();
    let mut spec = new_profile(true);
    ApiPreset::XAI.apply(&mut spec);
    let mut form = Form::profile("xai".into(), spec, true, false);
    let (_, nodes) = super::reasoning_tests::frame(&ctx, &mut form, Vec::new());
    assert!(
        !nodes
            .iter()
            .any(|(name, _)| name == ApiPreset::GEMINI.label)
    );
}

/// The `OpenAI` provider starts a profile on Responses; the dialect row offers both `OpenAI` APIs on
/// the same host, and the one chosen is the one saved.
#[test]
fn openai_starts_on_responses_and_the_dialect_row_switches_openai_apis() {
    let home = personal_home("tiny-app-tests");
    let ctx = tiny_ui::typeface::test_context();
    ctx.enable_accesskit();
    let mut form = Form::profile(String::new(), new_profile(true), false, false);
    click(&ctx, &mut form, ApiPreset::OPENAI.label);
    let openai = Some(ApiPreset::OPENAI.base_url);
    assert_eq!(
        fields(&form),
        ("openai", Some(ApiWire::OpenAiResponses), openai)
    );
    click(&ctx, &mut form, ApiWire::OpenAiChat.label());
    assert_eq!(fields(&form), ("openai", Some(ApiWire::OpenAiChat), openai));
    click(&ctx, &mut form, ApiWire::OpenAiResponses.label());
    let change = click(&ctx, &mut form, "Save").expect("Save gives a change");
    let settings = Some(PersonalSettings::load(home.path()).unwrap());
    let reply = change.run(home.path(), settings);
    assert!(reply.close_form, "{}", reply.status);
    let loaded = PersonalSettings::load(home.path()).unwrap();
    let saved = &loaded.config.agent.profiles["openai"];
    assert_eq!(saved.wire, Some(ApiWire::OpenAiResponses));
    assert_eq!(ApiPreset::of(saved), Some(ApiPreset::OPENAI));
}
