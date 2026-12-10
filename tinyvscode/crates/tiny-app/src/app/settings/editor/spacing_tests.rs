use super::{App, Section, Tab};
use egui::{RawInput, Rect, pos2, vec2};
use std::collections::HashMap;
use tiny_ui::design;

#[test]
fn settings_controls_remain_separate_and_reachable_at_narrow_and_wide_widths() {
    let (home, mut editor) = opened_settings();
    for width in [340., 980.] {
        for section in [
            Section::Api,
            Section::Mcp,
            Section::Cli,
            Section::Credentials,
            Section::Keys,
        ] {
            let ctx = tiny_ui::typeface::test_context();
            ctx.enable_accesskit();
            editor.section = section;
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(width, 740.))),
                    ..RawInput::default()
                },
                |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    editor.show(ui, false, home.path());
                },
            );
            out.textures_delta.clear();
            let nodes: HashMap<_, _> = out
                .platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .into_iter()
                .filter_map(|(_, n)| Some((n.label()?.trim().to_owned(), n.bounds()?)))
                .collect();
            let b = |name: &str| {
                nodes
                    .get(name)
                    .unwrap_or_else(|| panic!("Missing {name}: {:?}", nodes.keys()))
            };
            let actions = if section == Section::Api {
                vec![
                    "Pi models.json…",
                    "Review workspace providers…",
                    "Add API Provider",
                ]
            } else if section == Section::Mcp {
                vec!["Inspect workspace servers", "Add MCP Server"]
            } else {
                vec![]
            };
            for pair in actions.windows(2) {
                let gap = b(pair[1]).y0 - b(pair[0]).y1;
                assert!(
                    gap >= f64::from(design::UNIT),
                    "{width} width, {pair:?} have {gap} points separation"
                );
                assert!(b(pair[0]).height() >= f64::from(design::BUTTON));
            }
            match section {
                Section::Cli => {
                    assert!(
                        b("local").y0 - b("Add CLI Profile").y1 >= f64::from(2.0 * design::UNIT)
                    );
                    assert!(b("second_cli").y0 >= b("local").y1);
                }
                Section::Credentials => {
                    assert!(b("second Agent profile").y0 >= b("first Agent profile").y1);
                }
                Section::Keys => {
                    let keys: Vec<_> = nodes
                        .iter()
                        .filter(|(label, _)| label.contains("click, then press"))
                        .collect();
                    assert!(!keys.is_empty());
                    assert!(
                        keys.iter()
                            .all(|(_, r)| r.x0 >= 0.0 && r.x1 <= f64::from(width))
                    );
                }
                _ => {}
            }
            if section == Section::Api {
                assert!(b("second").y0 >= b("first").y1);
                let gap = b("first").y0 - b("Add API Provider").y1;
                assert!(gap >= f64::from(design::UNIT), "entry gap {gap}");
            }
        }
    }
}

fn write_fixture(home: &std::path::Path) {
    std::fs::write(
        home.join("config.toml"),
        r#"
[agent.pi_models]
enabled=false
[agent.profiles.first]
kind="api"
wire="openai-chat"
base_url="https://example.invalid/v1"
models=["first"]
auth="env"
api_key_env="TINY_FIRST"
[agent.profiles.second]
kind="api"
wire="openai-chat"
base_url="https://example.invalid/v1"
models=["second"]
auth="env"
api_key_env="TINY_SECOND"
[agent.profiles.local]
kind="acp"
program="/usr/bin/true"
[agent.profiles.second_cli]
kind="acp"
program="/usr/bin/true"
[mcp.servers.example]
command="/usr/bin/true"
"#,
    )
    .unwrap();
}

#[test]
fn form_inputs_and_actions_stay_inside_the_details_pane() {
    use super::forms::Form;
    use tiny_core::config::AuthKind;
    let (home, mut editor) = opened_settings();
    for width in [300.0, 980.0] {
        let cfg = &editor.settings.as_ref().unwrap().config;
        let drafts = [
            (
                Section::Api,
                Some(Form::profile(
                    "first".into(),
                    cfg.agent.profiles["first"].clone(),
                    true,
                    false,
                )),
            ),
            (
                Section::Cli,
                Some(Form::profile(
                    "local".into(),
                    cfg.agent.profiles["local"].clone(),
                    true,
                    false,
                )),
            ),
            (
                Section::Mcp,
                Some(Form::server(
                    "example".into(),
                    cfg.mcp.servers["example"].clone(),
                    true,
                )),
            ),
            (
                Section::Credentials,
                Some(Form::credential(
                    "first",
                    false,
                    AuthKind::Keychain,
                    "https://example.invalid",
                    None,
                )),
            ),
            (Section::Api, None),
        ];
        for (section, draft) in drafts {
            let ctx = tiny_ui::typeface::test_context();
            ctx.enable_accesskit();
            editor.section = section;
            editor.pi_import = draft.is_none().then(|| {
                super::pi_import::ImportView::new(
                    &editor.settings.as_ref().unwrap().config.agent.pi_models,
                )
            });
            editor.form = draft;
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 1024.0))),
                    ..Default::default()
                },
                |ui| {
                    editor.show(ui, false, home.path());
                },
            );
            out.textures_delta.clear();
            let nodes = out.platform_output.accesskit_update.unwrap().nodes;
            let controls: Vec<_> = nodes
                .iter()
                .filter(|(_, n)| {
                    matches!(
                        n.role(),
                        egui::Role::Button
                            | egui::Role::TextInput
                            | egui::Role::CheckBox
                            | egui::Role::RadioButton
                            | egui::Role::PasswordInput
                            | egui::Role::MultilineTextInput
                            | egui::Role::ComboBox
                    )
                })
                .filter_map(|(_, n)| Some((n.label(), n.bounds()?)))
                .collect();
            assert!(controls.len() >= 3, "{}", section.name());
            for (label, r) in controls {
                assert!(
                    r.x0 >= 0.0 && r.x1 <= f64::from(width),
                    "{} {label:?} at {width} has bounds {r:?}",
                    section.name()
                );
            }
        }
    }
}

fn opened_settings() -> (tempfile::TempDir, Box<super::SettingsEditor>) {
    let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-app-tests");
    std::fs::create_dir_all(&parent).unwrap();
    let home = tempfile::tempdir_in(parent).unwrap();
    write_fixture(home.path());
    let mut app = App::for_test(home.path().into(), home.path().into(), true);
    app.open_settings(None);
    let Tab::Settings(mut editor) = app.tabs.remove(0) else {
        unreachable!()
    };
    let loaded = editor.pending.take().unwrap().recv().unwrap();
    assert!(loaded.settings.is_some(), "{}", loaded.status);
    editor.settings = loaded.settings;
    (home, editor)
}

#[test]
fn shortcut_choices_wrap_inside_a_narrow_pane() {
    let (home, mut editor) = opened_settings();
    editor.section = Section::Keys;
    editor.keys.record("View: Toggle Terminal");
    for width in [300., 980.] {
        let ctx = tiny_ui::typeface::test_context();
        ctx.enable_accesskit();
        let mut out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(width, 740.))),
                ..RawInput::default()
            },
            |ui| {
                editor.show(ui, false, home.path());
            },
        );
        out.textures_delta.clear();
        let nodes: HashMap<_, _> = out
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .into_iter()
            .filter(|(_, n)| n.role() == egui::Role::Button)
            .filter_map(|(_, n)| Some((n.label()?.trim().to_owned(), n.bounds()?)))
            .collect();
        for label in ["Save", "Reset to Default", "Remove Shortcut", "Cancel"] {
            let r = nodes
                .get(label)
                .unwrap_or_else(|| panic!("{label} at {width}: {:?}", nodes.keys()));
            assert!(
                r.x0 >= 0.0 && r.x1 <= f64::from(width) && r.height() >= f64::from(design::BUTTON),
                "{label} at {width} has bounds {r:?}"
            );
        }
    }
}
