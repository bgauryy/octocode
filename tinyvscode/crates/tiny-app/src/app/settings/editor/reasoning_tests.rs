//! The API profile form's reasoning controls write `reasoning` and `max_output_tokens` into
//! the saved profile, and Model default clears them again.
use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
use tiny_core::config::{AgentKind, AgentProfile, ApiWire, AuthKind, PersonalSettings};
use tiny_core::config::{Config, ReasoningLevel};

use super::test_home::personal_home;
use super::{Form, operations::Change, reasoning};

/// Paints the form once with `events`; returns the change it produced and each labelled node.
pub(super) fn frame(
    ctx: &egui::Context,
    form: &mut Form,
    events: Vec<Event>,
) -> (Option<Change>, Vec<(String, Rect)>) {
    let mut change = None;
    let mut out = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(980., 2400.))),
            events,
            ..RawInput::default()
        },
        |ui| change = form.show(ui, false, &Config::default()),
    );
    out.textures_delta.clear();
    let nodes = out
        .platform_output
        .accesskit_update
        .map(|update| update.nodes)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(_, n)| {
            let b = n.bounds()?;
            #[expect(clippy::cast_possible_truncation, reason = "screen points")]
            let rect = Rect::from_min_max(
                pos2(b.x0 as f32, b.y0 as f32),
                pos2(b.x1 as f32, b.y1 as f32),
            );
            Some((n.label()?.trim().to_owned(), rect))
        })
        .collect();
    (change, nodes)
}

/// Clicks the node labelled `label`; returns the change the release produced.
pub(super) fn click(ctx: &egui::Context, form: &mut Form, label: &str) -> Option<Change> {
    let (_, nodes) = frame(ctx, form, Vec::new());
    let at = nodes
        .iter()
        .find(|(name, _)| name == label)
        .unwrap_or_else(|| panic!("{label} in {nodes:?}"))
        .1
        .center();
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(ctx, form, vec![Event::PointerMoved(at)]);
    frame(ctx, form, vec![button(true)]);
    frame(ctx, form, vec![button(false)]).0
}

fn saved(form: &mut Form, ctx: &egui::Context, home: &std::path::Path) -> AgentProfile {
    let change = click(ctx, form, "Save").expect("Save gives a change");
    assert!(matches!(change, Change::Profile(..)));
    let settings = PersonalSettings::load(home).unwrap();
    let reply = change.run(home, Some(settings));
    assert!(reply.close_form, "{}", reply.status);
    PersonalSettings::load(home).unwrap().config.agent.profiles["fixture"].clone()
}

#[test]
fn reasoning_choice_and_ceiling_are_saved_and_model_default_clears_them() {
    let home = personal_home("tiny-app-tests");
    let ctx = tiny_ui::typeface::test_context();
    ctx.enable_accesskit();
    let spec = AgentProfile {
        kind: AgentKind::Api,
        wire: Some(ApiWire::AnthropicMessages),
        base_url: Some("http://127.0.0.1:1/v1".into()),
        auth: AuthKind::None,
        ..AgentProfile::default()
    };
    let mut form = Form::profile("fixture".into(), spec, false, false);
    click(&ctx, &mut form, ReasoningLevel::Xhigh.label());
    click(&ctx, &mut form, reasoning::MAX_OUTPUT);
    for key in ["3", "2", "x", "0", "0", "0"] {
        frame(&ctx, &mut form, vec![Event::Text(key.into())]);
    }
    let profile = saved(&mut form, &ctx, home.path());
    assert_eq!(profile.reasoning, Some(ReasoningLevel::Xhigh));
    assert_eq!(profile.max_output_tokens, Some(32_000));

    let mut form = Form::profile("fixture".into(), profile, true, false);
    click(&ctx, &mut form, ReasoningLevel::DEFAULT_LABEL);
    click(&ctx, &mut form, reasoning::MAX_OUTPUT);
    for _ in 0..5 {
        let backspace = [true, false].map(|pressed| Event::Key {
            key: egui::Key::Backspace,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        frame(&ctx, &mut form, backspace.into());
    }
    let profile = saved(&mut form, &ctx, home.path());
    assert_eq!((profile.reasoning, profile.max_output_tokens), (None, None));
}
