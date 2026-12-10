//! `[cli_chat]` on the Providers page: each control writes `config.toml` through the
//! settings worker, the reply holds the reloaded `Config.cli_chat`, and a narrow pane keeps
//! every control inside it.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::{Event, Key, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
use tiny_core::agent::cli::headless::Provider;
use tiny_core::config::{CliAccess, CliChatConfig, PersonalSettings};

use super::test_home::{assert_unwritten, personal_home};
use super::{App, Section, SettingsEditor, Tab, cli_chat, detected::Login, detected::args_label};
use crate::agent::cli_chat::accounts::AccountState;
use tiny_core::agent::cli::headless::SignInState;

/// The page with Claude found at a fixture path and the other CLIs missing.
fn page(home: &Path) -> Box<SettingsEditor> {
    let mut app = App::for_test(home.into(), home.into(), true);
    app.open_settings(None);
    let Tab::Settings(mut editor) = app.tabs.remove(0) else {
        unreachable!("Settings opens its own tab")
    };
    editor.settings = editor.pending.take().unwrap().recv().unwrap().settings;
    editor.section = Section::Cli;
    editor.clis.wanted = false;
    editor.clis.found = Provider::ALL
        .into_iter()
        .map(|p| {
            (
                p,
                (p == Provider::Claude).then(|| PathBuf::from("/opt/fixture/claude")),
            )
        })
        .collect();
    editor
}

struct Frame {
    /// Each labelled node with its bounds.
    nodes: HashMap<String, Rect>,
    texts: Vec<String>,
}

/// Paints one frame of `editor` at `width` with `events`.
fn frame(
    ctx: &egui::Context,
    editor: &mut SettingsEditor,
    width: f32,
    events: Vec<Event>,
) -> Frame {
    let home = editor.home.clone();
    let mut out = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(width, 1400.))),
            events,
            ..RawInput::default()
        },
        |ui| {
            editor.show(ui, false, &home);
        },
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
    let texts = out
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
            _ => None,
        })
        .collect();
    Frame { nodes, texts }
}

fn context() -> egui::Context {
    let ctx = tiny_ui::typeface::test_context();
    ctx.enable_accesskit();
    ctx
}

/// Clicks the node labelled `label`, one event per frame as a person gives it.
fn click(ctx: &egui::Context, editor: &mut SettingsEditor, label: &str) {
    let shown = frame(ctx, editor, 980., Vec::new());
    let at = shown
        .nodes
        .get(label)
        .unwrap_or_else(|| panic!("{label} in {:?}", shown.nodes.keys()))
        .center();
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for events in [
        vec![Event::PointerMoved(at)],
        vec![button(true)],
        vec![button(false)],
    ] {
        frame(ctx, editor, 980., events);
    }
}

fn key(key: Key, modifiers: Modifiers) -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
        .into()
}

/// Clicks Claude's arguments field, replaces its line with `line` and presses Enter.
fn type_args(ctx: &egui::Context, editor: &mut SettingsEditor, line: &str) -> Frame {
    click(ctx, editor, &args_label(Provider::Claude.name()));
    frame(ctx, editor, 980., key(Key::A, Modifiers::COMMAND));
    frame(ctx, editor, 980., key(Key::Backspace, Modifiers::NONE));
    frame(ctx, editor, 980., vec![Event::Text(line.into())]);
    frame(ctx, editor, 980., key(Key::Enter, Modifiers::NONE))
}

/// Waits for the save the last frame started; returns the reloaded `[cli_chat]`, after
/// checking that a fresh load of `home` reads the same.
fn saved(editor: &mut SettingsEditor) -> CliChatConfig {
    let reply = editor
        .pending
        .take()
        .expect("a save started")
        .recv()
        .unwrap();
    let settings = reply.settings.expect("settings stay loaded");
    assert_eq!(reply.status, "Personal settings saved");
    let fresh = PersonalSettings::load(&editor.home)
        .unwrap()
        .config
        .cli_chat;
    assert_eq!(fresh, settings.config.cli_chat, "written to config.toml");
    let cli = settings.config.cli_chat.clone();
    editor.settings = Some(settings);
    cli
}

#[test]
fn each_access_choice_writes_the_settings_file() {
    let home = personal_home("cli-settings");
    let mut editor = page(home.path());
    let ctx = context();
    let shown = frame(&ctx, &mut editor, 980., Vec::new());
    assert!(
        shown.texts.iter().any(|t| t == cli_chat::ACCESS),
        "{:?}",
        shown.texts
    );
    assert!(
        shown.texts.iter().any(|t| t == CliAccess::Full.about()),
        "the default's note"
    );
    for access in [CliAccess::Edit, CliAccess::Own, CliAccess::Full] {
        click(&ctx, &mut editor, access.label());
        assert_eq!(saved(&mut editor).access, access);
        let shown = frame(&ctx, &mut editor, 980., Vec::new());
        assert!(
            shown.texts.iter().any(|t| t == access.about()),
            "{:?}",
            shown.texts
        );
    }
}

#[test]
fn the_mcp_switch_writes_the_settings_file() {
    let home = personal_home("cli-settings");
    let mut editor = page(home.path());
    let ctx = context();
    for on in [false, true] {
        click(&ctx, &mut editor, cli_chat::MCP_SERVERS);
        assert_eq!(saved(&mut editor).mcp_servers, on);
    }
}

#[test]
fn arguments_split_like_a_shell_and_empty_removes_them() {
    let home = personal_home("cli-settings");
    let mut editor = page(home.path());
    let ctx = context();
    type_args(
        &ctx,
        &mut editor,
        "--model opus --append-system-prompt 'be brief'",
    );
    let cli = saved(&mut editor);
    assert_eq!(
        cli.args["claude"],
        ["--model", "opus", "--append-system-prompt", "be brief"]
    );
    type_args(&ctx, &mut editor, "");
    assert!(saved(&mut editor).args.is_empty(), "empty removes the key");
    let text = std::fs::read_to_string(home.path().join("config.toml")).unwrap();
    assert!(!text.contains("claude"), "{text}");
}

#[test]
fn arguments_that_do_not_split_show_an_error_and_are_not_saved() {
    let home = personal_home("cli-settings");
    let mut editor = page(home.path());
    let ctx = context();
    type_args(&ctx, &mut editor, "--model 'opus");
    assert!(editor.pending.is_none(), "nothing to save");
    let shown = frame(&ctx, &mut editor, 980., Vec::new());
    assert!(
        shown
            .texts
            .iter()
            .any(|t| t.contains("unclosed '") && t.ends_with("Not saved.")),
        "{:?}",
        shown.texts
    );
    assert_unwritten(home.path());
}

#[test]
fn the_controls_stay_inside_a_narrow_pane() {
    let home = personal_home("cli-settings");
    let mut editor = page(home.path());
    for width in [300., 980.] {
        let shown = frame(&context(), &mut editor, width, Vec::new());
        let mut labels: Vec<String> = CliAccess::ALL.map(|a| a.label().to_owned()).into();
        labels.push(cli_chat::MCP_SERVERS.to_owned());
        labels.push(args_label(Provider::Claude.name()));
        for label in labels {
            let rect = shown
                .nodes
                .get(&label)
                .unwrap_or_else(|| panic!("{label} at {width}: {:?}", shown.nodes.keys()));
            assert!(
                rect.left() >= 0.0 && rect.right() <= width,
                "{label} at {width} has bounds {rect:?}"
            );
        }
        // Only an installed CLI has an arguments field.
        assert!(
            !shown
                .nodes
                .contains_key(&args_label(Provider::Codex.name()))
        );
    }
}

/// An installed CLI's account: the switch hides it from the panel, the credential choice is
/// saved per executable, API key mode shows where the key comes from, and Sign in asks the
/// app for a terminal tab running the vendor's own command. (Storing a key writes the OS
/// keychain, which tests leave alone.)
#[test]
fn a_cli_account_switch_credential_and_sign_in() {
    let home = personal_home("cli-settings");
    let mut editor = page(home.path());
    let ctx = context();
    click(&ctx, &mut editor, "Show in the agent panel");
    assert!(saved(&mut editor).disabled.contains("claude"));
    click(&ctx, &mut editor, "Show in the agent panel");
    assert!(saved(&mut editor).disabled.is_empty());

    click(
        &ctx,
        &mut editor,
        tiny_core::config::CliAuth::ApiKey.label(),
    );
    let cli = saved(&mut editor);
    assert_eq!(cli.auth["claude"], tiny_core::config::CliAuth::ApiKey);
    let shown = frame(&ctx, &mut editor, 980., Vec::new());
    assert!(
        shown.nodes.contains_key("Claude API key"),
        "{:?}",
        shown.nodes.keys()
    );
    let note =
        "No key stored: the environment's is used if set. It reaches the CLI as ANTHROPIC_API_KEY.";
    assert!(shown.texts.iter().any(|t| t == note), "{:?}", shown.texts);

    click(
        &ctx,
        &mut editor,
        tiny_core::config::CliAuth::Subscription.label(),
    );
    assert!(
        saved(&mut editor).auth.is_empty(),
        "the default is not written"
    );
    click(&ctx, &mut editor, "Sign in…");
    assert_eq!(
        editor.clis.login.take(),
        Some((
            Provider::Claude,
            PathBuf::from("/opt/fixture/claude"),
            Login::In
        ))
    );
    assert!(editor.pending.is_none(), "signing in saves nothing");
}

/// The row shows the sign-in state its status command read; Sign out, offered while not
/// signed out, asks the app for a terminal tab running the vendor's own sign-out.
#[test]
fn a_cli_row_shows_its_sign_in_state_and_signs_out() {
    let home = personal_home("cli-sign-in-state");
    let mut editor = page(home.path());
    let ctx = context();
    let signed_in = SignInState::SignedIn {
        account: Some("person@example.com".into()),
        plan: Some("team".into()),
    };
    editor
        .clis
        .accounts
        .set(Provider::Claude, AccountState::Read(signed_in));
    let shown = frame(&ctx, &mut editor, 980., Vec::new());
    let line = "Signed in · person@example.com (team)";
    assert!(shown.texts.iter().any(|t| t == line), "{:?}", shown.texts);
    // A CLI not found names the vendor's install command.
    let install = format!(
        "not installed · install with `{}`",
        Provider::Codex.install_hint().unwrap()
    );
    assert!(shown.texts.contains(&install), "{:?}", shown.texts);
    click(&ctx, &mut editor, "Sign out");
    assert_eq!(
        editor.clis.login.take(),
        Some((
            Provider::Claude,
            PathBuf::from("/opt/fixture/claude"),
            Login::Out
        ))
    );
    assert!(editor.pending.is_none(), "signing out saves nothing");

    let out = AccountState::Read(SignInState::SignedOut);
    editor.clis.accounts.set(Provider::Claude, out);
    let shown = frame(&ctx, &mut editor, 980., Vec::new());
    assert!(
        shown.texts.iter().any(|t| t == "Signed out"),
        "{:?}",
        shown.texts
    );
    assert!(
        !shown.nodes.contains_key("Sign out"),
        "nothing to sign out of"
    );

    let hint = "Sign in from a terminal: `claude auth login`";
    let unknown = AccountState::Read(SignInState::Unknown(hint.into()));
    editor.clis.accounts.set(Provider::Claude, unknown);
    let shown = frame(&ctx, &mut editor, 980., Vec::new());
    assert!(shown.texts.iter().any(|t| t == hint), "{:?}", shown.texts);
}

#[test]
fn provider_cards_open_the_vendor_api_even_without_its_cli() {
    for preset in tiny_core::config::ApiPreset::ALL {
        let home = personal_home("cli-settings");
        let mut editor = page(home.path());
        let ctx = context();
        let add = format!("Set up {} API", preset.label);
        click(&ctx, &mut editor, &add);
        let shown = frame(&ctx, &mut editor, 980., Vec::new());
        assert!(shown.texts.iter().any(|text| text == preset.base_url));
        assert!(shown.nodes.contains_key("Save to models.json"));
    }
}
