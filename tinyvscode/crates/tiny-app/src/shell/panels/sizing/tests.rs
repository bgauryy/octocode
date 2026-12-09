use super::*;

#[test]
fn a_wide_chat_uses_the_available_room_until_its_divider_is_dragged() {
    let temp = tempfile::TempDir::new().unwrap();
    let mut app = App::for_test(
        temp.path().join("home"),
        temp.path().join("workspace"),
        true,
    );
    app.agent.tab = AgentTab::Chat;
    app.show_agent_panel = true;
    app.ui_state.right_panel_focus = RightPanelFocus::Agent;
    let ctx = tiny_ui::typeface::test_context();
    let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1728.0, 1117.0));
    let draw = |app: &mut App| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                app.layout_docks(ui, Color32::BLACK);
            },
        );
        output.textures_delta.clear();
        app.ui_state.right_panel_width
    };
    assert!(draw(&mut app) > design::PLUGIN_PANEL_WIDTH * 1.5);
    app.ui_state.preferred_right_panel_width = Some(345.0);
    assert!((draw(&mut app) - 345.0).abs() < 1.0);
}

#[test]
fn both_visible_docks_leave_room_and_keep_dimensions_after_window_resize() {
    let temp = tempfile::TempDir::new().unwrap();
    let mut app = App::for_test(
        temp.path().join("home"),
        temp.path().join("workspace"),
        false,
    );
    app.show_sidebar = true;
    app.show_terminal = true;
    app.show_agent_panel = true;
    app.side_width = Some(320.0);
    app.terminal_height = Some(260.0);
    app.ui_state.preferred_right_panel_width = Some(296.0);
    let ctx = tiny_ui::typeface::test_context();

    let mut layout = |width: f32, height: f32, expected: (f32, f32)| {
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                ui.add_space(crate::shell::top_bar::TOP_BAR_HEIGHT + design::ROW);
                Panel::left("test-rail")
                    .exact_size(design::RAIL)
                    .show(ui, |_| ());
                app.layout_docks(ui, app.theme.panel);
                let editor = ui.available_rect_before_wrap();
                assert!(editor.width() >= expected.0 - 1.0, "{editor:?}");
                assert!(editor.height() >= expected.1 - 1.0, "{editor:?}");
            },
        );
        out.textures_delta.clear();
    };
    layout(640.0, 400.0, (EDITOR_WIDTH, EDITOR_HEIGHT));
    layout(1280.0, 840.0, (600.0, 500.0));
    assert_eq!(app.side_width, Some(320.0));
    assert_eq!(app.terminal_height, Some(260.0));
    assert!((app.ui_state.right_panel_width - 296.0).abs() < 1.0);
}

#[test]
fn compact_terminal_reserves_editor_space_and_larger_window_restores_preference() {
    let body = 400.0 - crate::shell::top_bar::TOP_BAR_HEIGHT - design::ROW;
    let preferred = Some(260.0);
    let (compact, _) = bottom_sizes(body, false, preferred);
    assert!(body - compact >= EDITOR_HEIGHT);
    assert!(compact >= TERMINAL_MIN);
    assert!((bottom_sizes(800.0, false, preferred).0 - 260.0).abs() < 1.0);
}

#[test]
fn compact_left_and_right_docks_share_width_without_erasing_preferences() {
    let available = 640.0 - design::RAIL;
    let right_min = *design::PLUGIN_PANEL_WIDTH_RANGE.start();
    let (compact, _) = side_sizes(available, true, EDITOR_WIDTH, Some(375.0));
    assert!(compact >= SIDEBAR_MIN);
    assert!(available - compact - right_min >= EDITOR_WIDTH);
    assert!((side_sizes(1200.0, true, EDITOR_WIDTH, Some(375.0)).0 - 375.0).abs() < 1.0);
}

#[test]
fn a_compact_chat_shares_space_with_an_untouched_sidebar_and_terminal() {
    let temp = tempfile::TempDir::new().unwrap();
    let mut app = App::for_test(
        temp.path().join("home"),
        temp.path().join("workspace"),
        true,
    );
    app.show_sidebar = true;
    app.show_terminal = true;
    app.show_agent_panel = true;
    app.agent.tab = AgentTab::Chat;
    app.ui_state.right_panel_focus = RightPanelFocus::Agent;
    let ctx = tiny_ui::typeface::test_context();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(782.0, 650.0),
            )),
            ..Default::default()
        },
        |ui| {
            ui.add_space(crate::shell::top_bar::TOP_BAR_HEIGHT + design::ROW);
            Panel::left("test-rail")
                .exact_size(design::RAIL)
                .show(ui, |_| ());
            let before = ui.available_rect_before_wrap();
            app.layout_docks(ui, app.theme.panel);
            let editor = ui.available_rect_before_wrap();
            assert!(editor.width() >= EDITOR_WIDTH - 1.0);
            assert!(before.bottom() - editor.bottom() < TERMINAL_DEFAULT);
        },
    )
    .textures_delta
    .clear();
    assert!(app.ui_state.right_panel_width >= design::PLUGIN_PANEL_WIDTH - 1.0);
    assert!(app.terminal_height.is_none());
    assert!(app.side_width.is_none());
}
