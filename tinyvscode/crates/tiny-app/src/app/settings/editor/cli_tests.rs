//! The CLIs found on this machine, on the Installed CLIs page.
use std::path::PathBuf;

use egui::{RawInput, Rect, pos2, vec2};
use tiny_core::agent::cli::headless::Provider;

use super::test_home::personal_home;
use super::{App, Section, Tab};

/// Draws the settings tab of `app` once and returns every painted text.
fn texts(app: &mut App) -> Vec<String> {
    let ctx = tiny_ui::typeface::test_context();
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(980., 1200.))),
            ..Default::default()
        },
        |ui| app.settings_pane(ui, app.active_tab),
    );
    output.textures_delta.clear();
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
            _ => None,
        })
        .collect()
}

fn opened(app: &mut App) -> &mut super::SettingsEditor {
    app.open_settings(None);
    let Some(Tab::Settings(editor)) = app.tabs.get_mut(app.active_tab) else {
        unreachable!("Settings opens its own tab")
    };
    editor.settings = editor.pending.take().unwrap().recv().unwrap().settings;
    editor.section = Section::Cli;
    editor
}

#[test]
fn opening_the_page_starts_the_lookup_off_the_ui_thread() {
    let home = personal_home("tiny-app-tests");
    let mut app = App::for_test(home.path().into(), home.path().into(), true);
    opened(&mut app);
    let painted = texts(&mut app);
    assert!(app.agent.cli_chat.discovering());
    assert!(
        painted.iter().any(|t| t == "Looking for installed CLIs…"),
        "{painted:?}"
    );
}

#[test]
fn rows_come_from_the_catalog_and_a_missing_cli_names_its_install() {
    let home = personal_home("tiny-app-tests");
    let mut app = App::for_test(home.path().into(), home.path().into(), true);
    let claude = PathBuf::from("/opt/fixture/bin/claude");
    app.agent.cli_chat.available = Provider::ALL
        .into_iter()
        .map(|p| (p, (p == Provider::Claude).then(|| claude.clone())))
        .collect();
    // The catalog above stands for a finished lookup.
    opened(&mut app).clis.wanted = false;
    let painted = texts(&mut app);
    assert!(!app.agent.cli_chat.discovering());
    let has = |part: &str| painted.iter().any(|t| t.contains(part));
    assert!(has("Detected on this machine"), "{painted:?}");
    assert!(has("with their own login"), "{painted:?}");
    assert!(has("/opt/fixture/bin/claude"), "{painted:?}");
    for provider in Provider::ALL {
        assert!(has(provider.name()), "{} in {painted:?}", provider.name());
        if provider != Provider::Claude {
            let hint = provider.install_hint().map_or_else(
                || format!("not installed · install `{}`", provider.executable()),
                |command| format!("not installed · install with `{command}`"),
            );
            assert!(has(&hint), "{hint} in {painted:?}");
        }
    }
}
