use super::ChatMode;
use crate::app::App;
use crate::shell::smoke::button_rect;

fn click(ctx: &egui::Context, app: &mut App, bounds: egui::Rect, label: &str) {
    let frame = |app: &mut App, events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                events,
                ..Default::default()
            },
            |ui| app.right_panel(ui),
        )
        .drop_without_applying_deltas();
    };
    frame(app, vec![]);
    let pos = button_rect(ctx, label).expect(label).center();
    for pressed in [true, false] {
        frame(
            app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
}

/// Both sides of the switch stay on screen at dock widths, in either mode, and a click moves
/// the panel to that side without starting a CLI run or a terminal agent.
#[test]
fn the_switch_moves_between_tiny_agent_and_cli_without_launching_either() {
    for width in [220.0, 320.0, 480.0] {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        app.show_agent_panel = true;
        let ctx = tiny_ui::typeface::test_context();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.0));
        for (from, to) in [
            (ChatMode::TinyAgent, ChatMode::Cli),
            (ChatMode::Cli, ChatMode::TinyAgent),
        ] {
            assert_eq!(app.chat_mode(), from);
            click(&ctx, &mut app, bounds, to.button());
            for mode in [ChatMode::TinyAgent, ChatMode::Cli] {
                let name = mode.button();
                let rect = button_rect(&ctx, name).expect(name);
                assert!(bounds.contains_rect(rect), "{width}: {rect:?}");
            }
            assert_eq!(app.chat_mode(), to, "{width}");
            assert!(app.show_agent_panel);
            assert!(app.agent.cli_chat.sessions.iter().all(|s| !s.running()));
            assert!(app.agent.terminal_id.is_none());
        }
    }
}

/// Choosing the side already shown changes nothing.
#[test]
fn choosing_the_current_side_is_a_no_op() {
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    app.set_chat_mode(ChatMode::Cli);
    app.agent.cli_chat.sessions[0].draft = "kept".into();
    app.set_chat_mode(ChatMode::Cli);
    assert_eq!(app.chat_mode(), ChatMode::Cli);
    assert_eq!(app.agent.cli_chat.sessions[0].draft, "kept");
}

/// With no API profile, the Tiny Agent side says what it needs instead of an empty log:
/// one click opens the API providers, the other moves to the CLI side.
#[test]
fn tiny_agent_without_an_api_profile_offers_setup_and_the_cli() {
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    app.show_agent_panel = true;
    assert!(app.tiny_agent_needs_setup());
    let ctx = tiny_ui::typeface::test_context();
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 600.0));
    click(&ctx, &mut app, bounds, "Set up API provider");
    assert!(
        app.actions
            .iter()
            .any(|a| matches!(a, crate::app::Action::OpenApiSettings))
    );
    click(&ctx, &mut app, bounds, "Use a CLI instead");
    assert_eq!(app.chat_mode(), ChatMode::Cli);
}

/// Set up API provider lands on the API Providers & Models page, not the first page.
#[test]
fn set_up_api_provider_opens_the_api_page() {
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    app.actions.push(crate::app::Action::OpenApiSettings);
    app.run_actions();
    assert_eq!(app.settings_section(), Some("API Providers & Models"));
}
