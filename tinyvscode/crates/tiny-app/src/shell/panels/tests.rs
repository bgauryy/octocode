use eframe::egui::{self, Context, Event, Key, Modifiers, PointerButton, RawInput};

use super::dialogs::ask;

const BUTTONS: [&str; 3] = ["Save", "Don't save", "Cancel"];

/// One frame with the question on show and these events; returns its answer.
fn frame(ctx: &Context, events: Vec<Event>) -> Option<usize> {
    let theme = tiny_ui::theme::Theme::light();
    let mut answer = None;
    let input = RawInput {
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        answer = ask(ui.ctx(), &theme, "Close?", &BUTTONS, |ui| {
            ui.label("Your edits are lost.");
        });
    });
    output.textures_delta.clear();
    answer
}

#[test]
fn a_click_on_each_button_answers_with_that_button() {
    for (index, label) in BUTTONS.into_iter().enumerate() {
        let ctx = tiny_ui::typeface::test_context();
        // The first frame lays the dialog out; the pointer arrives, presses, releases.
        assert_eq!(frame(&ctx, Vec::new()), None);
        assert_eq!(frame(&ctx, Vec::new()), None);
        let pos = crate::shell::smoke::button_rect(&ctx, label)
            .unwrap()
            .center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(frame(&ctx, vec![Event::PointerMoved(pos)]), None);
        assert_eq!(frame(&ctx, vec![button(true)]), None);
        assert_eq!(frame(&ctx, vec![button(false)]), Some(index), "{label}");
    }
}

#[test]
fn escape_answers_with_the_last_button() {
    let ctx = tiny_ui::typeface::test_context();
    frame(&ctx, Vec::new());
    let escape = Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    assert_eq!(frame(&ctx, vec![escape]), Some(BUTTONS.len() - 1));
}

#[test]
fn toast_stays_at_window_bottom_right_after_resize() {
    let ctx = tiny_ui::typeface::test_context();
    let theme = tiny_ui::theme::Theme::dark();
    let mut notifications = crate::shell::notify_view::Notifications::new();
    notifications.center.post(
        tiny_core::notify::Notification::from_notice("Build succeeded", false),
        &crate::shell::notify_view::NeverChoices(None),
    );
    for size in [
        egui::vec2(1280., 800.),
        egui::vec2(640., 480.),
        egui::vec2(320., 480.),
        egui::vec2(1600., 900.),
    ] {
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        for _ in 0..2 {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(viewport),
                    ..Default::default()
                },
                |ui| {
                    notifications.toasts(ui.ctx(), &theme, false);
                },
            );
            output.textures_delta.clear();
        }
        let pad = f32::from(tiny_ui::design::PAD);
        let edge = egui::Rect::from_min_size(
            egui::pos2(
                size.x - pad - 2.,
                size.y - tiny_ui::design::STATUS_HEIGHT - pad - 2.,
            ),
            egui::vec2(1., 1.),
        );
        assert!(
            notifications.covers_rect(Some(edge)),
            "toast must follow resized window edge"
        );
    }
}

#[test]
fn unified_right_panel_and_quick_open_hash_redirect() {
    let home = tempfile::TempDir::new().unwrap();
    let ws = tempfile::TempDir::new().unwrap();
    std::fs::write(ws.path().join("lib.rs"), "pub struct Demo {}\n").unwrap();
    let mut app =
        crate::app::App::for_test(home.path().to_path_buf(), ws.path().to_path_buf(), true);
    app.config.agent.mcp = false;
    app.show_agent_panel = true;
    app.ui_state.right_panel_focus = crate::app::ui_state::RightPanelFocus::Agent;

    let ctx = tiny_ui::typeface::test_context();
    let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
    let mut out = ctx.run_ui(
        RawInput {
            screen_rect: Some(viewport),
            ..Default::default()
        },
        |ui| app.panels(ui),
    );
    out.textures_delta.clear();
    assert!(
        (200.0..=360.0).contains(&app.ui_state.right_panel_width),
        "expected single ~300px right panel, got {}",
        app.ui_state.right_panel_width
    );
    app.toggle_right_panel();
    assert!(!app.is_right_panel_open());

    // `#query` in Quick Open (`OverlayKind::Files`) redirects to `OverlayKind::Symbols`.
    let mut files_overlay = crate::shell::overlay::Overlay::with_query(
        crate::shell::overlay::OverlayKind::Files,
        "#Demo".to_owned(),
    );
    let mut out2 = ctx.run_ui(
        RawInput {
            screen_rect: Some(viewport),
            ..Default::default()
        },
        |ui| {
            let _ = files_overlay.show(ui.ctx(), &mut app);
        },
    );
    out2.textures_delta.clear();
    assert!(
        app.smoke_state().contains("overlay=Some(Symbols)"),
        "expected Symbols overlay after `#Demo`, got {}",
        app.smoke_state()
    );
}

#[test]
fn palette_temporarily_suppresses_toasts_and_keeps_their_contents() {
    let ctx = tiny_ui::typeface::test_context();
    let mut notifications = crate::shell::notify_view::Notifications::new();
    notifications.center.post(
        tiny_core::notify::Notification::from_notice("Notice", false),
        &crate::shell::notify_view::NeverChoices(None),
    );
    let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 400.));
    for shown in [true, false, true] {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(viewport),
                ..Default::default()
            },
            |ui| {
                notifications.toasts(ui.ctx(), &tiny_ui::theme::Theme::dark(), !shown);
            },
        );
        output.textures_delta.clear();
        assert_eq!(notifications.covers_rect(Some(viewport)), shown);
        assert_eq!(notifications.center.visible().count(), 1);
    }
}

#[test]
fn long_consent_body_leaves_every_action_inside_the_window() {
    let ctx = tiny_ui::typeface::test_context();
    let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 400.));
    for _ in 0..3 {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(viewport),
                ..Default::default()
            },
            |ui| {
                ask(
                    ui.ctx(),
                    &tiny_ui::theme::Theme::dark(),
                    "Install plugin?",
                    &["Approve & Install", "Cancel"],
                    |ui| {
                        for n in 0..100 {
                            ui.label(format!("Permission {n}"));
                        }
                    },
                );
            },
        );
        output.textures_delta.clear();
    }
    for label in ["Approve & Install", "Cancel"] {
        assert!(viewport.contains_rect(crate::shell::smoke::button_rect(&ctx, label).unwrap()));
    }
}

#[test]
fn problems_command_gives_keyboard_focus_with_pointer_outside_the_panel() {
    use crate::app::{Action, App};
    use tiny_core::lsp::{Diagnostic, Severity};

    let temp = tempfile::TempDir::new().unwrap();
    let mut app = App::for_test(
        temp.path().join("home"),
        temp.path().join("workspace"),
        false,
    );
    let file = temp.path().join("workspace/src/lib.rs");
    let diagnostic = |line| Diagnostic {
        line,
        column: 1,
        end_line: line,
        end_column: 2,
        severity: Severity::Error,
        message: format!("Problem at line {line}"),
    };
    app.diagnostics
        .insert(file.clone(), vec![diagnostic(2), diagnostic(7)].into());
    app.actions.push(Action::ShowProblems);
    app.run_actions();

    let ctx = tiny_ui::typeface::test_context();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 400.0));
    let frame = |app: &mut App, events| {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                egui::Panel::bottom("problems-test")
                    .exact_size(110.0)
                    .show(ui, |ui| app.problems_panel_view(ui));
            },
        );
        output.textures_delta.clear();
    };
    frame(&mut app, vec![Event::PointerMoved(egui::pos2(20.0, 20.0))]);
    let key = |key, pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    frame(&mut app, vec![key(Key::ArrowDown, true)]);
    assert_eq!(app.ui_state.problems_cursor, 1);
    frame(
        &mut app,
        vec![key(Key::ArrowDown, false), key(Key::Enter, true)],
    );
    assert!(app.actions.iter().any(|action| matches!(action,
        Action::OpenFileAt(opened, 7) if opened == &file
    )));
}

#[test]
fn compact_windows_defer_the_setup_offer_but_show_errors() {
    use tiny_core::notify::{Level, Notification, Source};
    let ctx = tiny_ui::typeface::test_context();
    let theme = tiny_ui::theme::Theme::dark();
    let choices = crate::shell::notify_view::NeverChoices(None);
    let mut notices = crate::shell::notify_view::Notifications::new();
    notices.center.post(
        Notification::new(
            crate::lsp::offer::PROJECT_OFFER_KEY,
            "Set up languages",
            Level::Info,
            Source::Lsp,
        ),
        &choices,
    );
    for (height, expected) in [(400.0, false), (800.0, true), (400.0, false)] {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, height));
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ui| {
                notices.toasts(ui.ctx(), &theme, false);
            },
        );
        output.textures_delta.clear();
        assert_eq!(notices.covers_rect(Some(rect)), expected);
        assert_eq!(notices.center.visible().count(), 1);
    }
    notices
        .center
        .post(Notification::from_notice("Save failed", true), &choices);
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 400.0));
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        },
        |ui| {
            notices.toasts(ui.ctx(), &theme, false);
        },
    );
    output.textures_delta.clear();
    assert!(notices.covers_rect(Some(rect)));
}

#[test]
fn status_labels_keep_descenders_inside_their_hit_targets() {
    for scale in [1.0, 1.5, 2.0] {
        let ctx = tiny_ui::typeface::test_context();
        ctx.set_pixels_per_point(scale);
        let mut target = egui::Rect::NOTHING;
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            target = super::status_item(ui, "Agent", ui.visuals().text_color(), "Open agent").rect;
        });
        output.textures_delta.clear();
        for shape in &output.shapes {
            if let egui::Shape::Text(text) = &shape.shape {
                let ink = text.galley.mesh_bounds.translate(text.pos.to_vec2());
                assert!(
                    ink.top() >= target.top() + 2.0 && ink.bottom() <= target.bottom() - 2.0,
                    "{scale}: status ink {ink:?} needs breathing room in {target:?}"
                );
            }
        }
    }
}

#[test]
fn status_bar_ink_stays_inside_the_window() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/ux-components/tests");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let mut app = crate::app::App::for_test(dir.path().join("home"), dir.path().into(), true);
    app.config.agent.mcp = false;
    let ctx = tiny_ui::typeface::test_context();
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
    for _ in 0..3 {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ui| app.panels(ui),
        );
        output.textures_delta.clear();
        for shape in &output.shapes {
            if let egui::Shape::Text(text) = &shape.shape
                && text.galley.text() == "Agent"
            {
                let ink = text.galley.mesh_bounds.translate(text.pos.to_vec2());
                assert!(
                    ink.bottom() <= bounds.bottom() - tiny_ui::design::UNIT,
                    "Agent descender is at the window edge: {ink:?}"
                );
            }
        }
    }
}
