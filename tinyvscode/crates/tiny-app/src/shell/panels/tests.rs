use eframe::egui::{self, Context, Event, Key, Modifiers, PointerButton, RawInput};

use super::dialogs::ask;

const BUTTONS: [&str; 3] = ["Save", "Don't save", "Cancel"];

/// One frame with the question on show and these events; returns its answer.
fn frame(ctx: &Context, events: Vec<Event>) -> Option<usize> {
    let theme = crate::look::theme::Theme::light();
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
        let ctx = crate::look::typeface::test_context();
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
    let ctx = crate::look::typeface::test_context();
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
fn toast_steps_aside_for_open_right_panel() {
    let ctx = crate::look::typeface::test_context();
    let theme = crate::look::theme::Theme::dark();
    let mut notifications = crate::shell::notify_view::Notifications::new();
    notifications.center.post(
        tiny_notify::Notification::from_notice("Build succeeded", false),
        &crate::shell::notify_view::NeverChoices(None),
    );
    let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
    let right_panel_width = 300.0;
    let right_panel_rect = egui::Rect::from_min_max(
        egui::pos2(1280.0 - right_panel_width, 0.0),
        egui::pos2(1280.0, 800.0),
    );
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(viewport),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            notifications.toasts(ui.ctx(), &theme, right_panel_width);
        });
        out.textures_delta.clear();
    }
    assert!(
        !notifications.covers_rect(Some(right_panel_rect)),
        "toast must sit to the left of the open Right Panel"
    );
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

    let ctx = crate::look::typeface::test_context();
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
