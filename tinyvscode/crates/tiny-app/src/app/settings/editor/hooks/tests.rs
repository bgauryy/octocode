use super::*;
use egui::{Event, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};

fn frame(ctx: &egui::Context, profile: &mut AgentProfile, events: Vec<Event>) -> egui::FullOutput {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(800., 1000.))),
            events,
            ..Default::default()
        },
        |ui| show(ui, profile),
    );
    output.textures_delta.clear();
    output
}

fn click(ctx: &egui::Context, profile: &mut AgentProfile, label: &str) {
    let out = frame(ctx, profile, vec![]);
    let point = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::epaint::Shape::Text(text) if text.galley.job.text == label => {
                Some(text.visual_bounding_rect().center())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing {label}"));
    for pressed in [true, false] {
        frame(
            ctx,
            profile,
            vec![
                Event::PointerMoved(point),
                Event::PointerButton {
                    pos: point,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
}

#[test]
fn tiny_agent_hook_controls_add_persist_and_remove() {
    let context = tiny_ui::typeface::test_context();
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        context.style_mut_of(theme, |style| style.animation_time = 0.0);
    }
    let mut profile = AgentProfile {
        kind: AgentKind::Api,
        wire: Some(tiny_core::config::ApiWire::OpenAiChat),
        base_url: Some("http://127.0.0.1:8080".into()),
        auth: tiny_core::config::AuthKind::None,
        ..Default::default()
    };
    frame(&context, &mut profile, vec![]);
    click(&context, &mut profile, "Tiny Agent hooks");
    click(&context, &mut profile, "Add hook");
    assert_eq!(profile.hooks.len(), 1);
    click(&context, &mut profile, "Installed plugin module");
    assert_eq!(profile.hooks[0].plugin.as_deref(), Some(""));
    profile.hooks[0].plugin = Some("policy".into());
    profile.hooks[0].wasm_path = "hooks/check.wasm".into();
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/wasm-hook-ui");
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = tempfile::tempdir_in(scratch).unwrap();
    super::super::test_home::pi_off(dir.path());
    let mut settings = tiny_core::config::PersonalSettings::load(dir.path()).unwrap();
    settings.save_profile("hooked", &profile, false).unwrap();
    assert_eq!(
        tiny_core::config::PersonalSettings::load(dir.path())
            .unwrap()
            .config
            .agent
            .profiles["hooked"]
            .hooks,
        profile.hooks
    );
    click(&context, &mut profile, "Remove hook");
    assert!(profile.hooks.is_empty());
    settings.save_profile("hooked", &profile, false).unwrap();
    assert!(
        tiny_core::config::PersonalSettings::load(dir.path())
            .unwrap()
            .config
            .agent
            .profiles["hooked"]
            .hooks
            .is_empty()
    );
}

#[test]
fn external_agents_have_no_hook_controls() {
    for kind in [AgentKind::Terminal, AgentKind::Acp, AgentKind::Codex] {
        let context = tiny_ui::typeface::test_context();
        let mut profile = AgentProfile {
            kind,
            ..Default::default()
        };
        let out = frame(&context, &mut profile, vec![]);
        assert!(!out.shapes.iter().any(|s| matches!(&s.shape, egui::epaint::Shape::Text(text) if text.galley.job.text.contains("hook"))));
        assert!(profile.hooks.is_empty());
    }
}
