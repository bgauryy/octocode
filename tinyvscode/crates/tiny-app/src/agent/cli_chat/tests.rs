use super::session::{Phase, Turn};
use super::{MAX_SESSIONS, Outcome, Session};
use crate::app::App;
use crate::shell::smoke::button_rect;
use tiny_core::agent::cli::headless::{Event, Provider};

fn frame(ctx: &egui::Context, app: &mut App, width: f32, events: Vec<egui::Event>) {
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.0));
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(bounds),
            events,
            ..Default::default()
        },
        |ui| app.cli_chat_panel(ui),
    )
    .drop_without_applying_deltas();
}

fn click(ctx: &egui::Context, app: &mut App, width: f32, label: &str) {
    frame(ctx, app, width, vec![]);
    let pos = button_rect(ctx, label).expect(label).center();
    for pressed in [true, false] {
        let events = vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        frame(ctx, app, width, events);
    }
}

#[test]
fn cli_composer_and_send_stay_reachable_and_missing_provider_cannot_launch() {
    for width in [300.0, 600.0] {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        app.agent.cli_chat.open = true;
        app.agent.cli_chat.sessions[0].draft = "hello".into();
        let ctx = tiny_ui::typeface::test_context();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.0));
        click(&ctx, &mut app, width, "CLI Send");
        for name in [
            "CLI composer",
            "CLI Send",
            "New CLI session",
            "Chat mode: CLI",
        ] {
            let rect = button_rect(&ctx, name).expect(name);
            assert!(bounds.contains_rect(rect), "{width} {name}: {rect:?}");
        }
        assert!(app.agent.cli_chat.sessions.iter().all(|s| !s.running()));
        assert_eq!(app.agent.cli_chat.sessions[0].draft, "hello");
        assert!(app.agent.acp.client.is_none());
    }
}

/// Sessions are independent: each keeps its CLI, draft and turns, a fresh one is reused
/// rather than piling up, and closing the last leaves one empty session.
#[test]
fn sessions_keep_their_own_provider_draft_and_turns() {
    let mut chat = super::CliChat::default();
    chat.sessions[0].draft = "for claude".into();
    chat.new_session(Provider::Codex);
    assert_eq!(chat.sessions.len(), 1, "a fresh session is reused");
    assert_eq!(chat.active().provider, Provider::Codex);
    chat.active_mut().turns.push(Turn::default());
    chat.new_session(Provider::Claude);
    assert_eq!(chat.sessions.len(), 2);
    chat.active_mut().draft = "second".into();
    assert_eq!(
        chat.sessions.iter().map(|s| s.provider).collect::<Vec<_>>(),
        [Provider::Codex, Provider::Claude]
    );
    assert_eq!(chat.sessions[0].draft, "for claude");
    chat.open_provider(Provider::Codex);
    assert_eq!(chat.active, 0);
    for _ in 0..MAX_SESSIONS * 2 {
        chat.active_mut().turns.push(Turn::default());
        chat.new_session(Provider::Cursor);
    }
    assert!(chat.sessions.len() <= MAX_SESSIONS);
    while chat.sessions.len() > 1 {
        chat.close(0);
    }
    chat.close(0);
    assert_eq!(chat.sessions.len(), 1);
    assert!(chat.active().fresh());
}

fn running(provider: Provider) -> Session {
    let mut session = Session::new(1, provider);
    session.turns.push(Turn {
        prompt: "go".into(),
        ..Turn::default()
    });
    session.phase = Phase::Thinking;
    session
}

/// A CLI streams no reasoning, so the wait says what it can: thinking before any output,
/// the step the CLI started, then the reply; the end says how the turn ended.
#[test]
fn the_live_line_follows_the_cli_and_the_turn_records_how_it_ended() {
    let mut session = running(Provider::Claude);
    assert_eq!(session.phase.label(), "Thinking…");
    assert!(!session.apply(Event::Detail("{\"type\":\"system\"}".into())));
    assert_eq!(session.phase, Phase::Thinking);
    session.apply(Event::Activity("Read".into()));
    assert_eq!(session.phase.label(), "Working · Read…");
    session.apply(Event::Text("hi".into()));
    assert_eq!(session.phase, Phase::Responding);
    session.apply(Event::Session("abc".into()));
    assert!(session.apply(Event::Finished {
        success: true,
        cancelled: false,
    }));
    let turn = &session.turns[0];
    assert_eq!(
        (turn.outcome.clone(), turn.reply.as_str()),
        (Outcome::Done, "hi")
    );
    assert_eq!(turn.steps, ["Read"]);
    assert_eq!(session.resume.as_deref(), Some("abc"));
    assert_eq!(session.phase, Phase::Idle);

    let mut failed = running(Provider::Codex);
    failed.apply(Event::Error("not signed in".into()));
    failed.apply(Event::Finished {
        success: false,
        cancelled: false,
    });
    assert_eq!(
        failed.turns[0].outcome,
        Outcome::Failed("not signed in".into())
    );

    let mut stopped = running(Provider::Codex);
    stopped.phase = Phase::Stopping;
    stopped.apply(Event::Activity("ls".into()));
    assert_eq!(stopped.phase, Phase::Stopping);
    stopped.apply(Event::Finished {
        success: false,
        cancelled: true,
    });
    assert_eq!(stopped.turns[0].outcome, Outcome::Stopped);

    let mut vanished = running(Provider::Claude);
    vanished.finish();
    assert!(matches!(vanished.turns[0].outcome, Outcome::Failed(_)));
}

/// The real path with a stand-in CLI: Send starts the process, the panel shows the live line
/// while it waits, and the reply lands in the session that sent it, not in another one.
#[cfg(unix)]
#[test]
fn a_sent_message_shows_thinking_then_the_reply_in_its_own_session() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let cli = home.path().join("fake-claude");
    std::fs::write(
        &cli,
        "#!/bin/sh\nsleep 0.4\n\
         echo '{\"type\":\"assistant\",\"session_id\":\"s1\",\"message\":{\"content\":[{\"type\":\"tool_use\",\"name\":\"Read\"}]}}'\n\
         sleep 0.2\n\
         echo '{\"type\":\"assistant\",\"session_id\":\"s1\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"PONG\"}]}}'\n",
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let state = &mut app.agent.cli_chat;
    state.open = true;
    state.available = vec![(Provider::Claude, Some(cli)), (Provider::Codex, None)];
    state.active_mut().turns.push(Turn::default());
    state.new_session(Provider::Claude);
    state.active_mut().draft = "ping".into();
    let ctx = tiny_ui::typeface::test_context();
    click(&ctx, &mut app, 400.0, "CLI Send");
    assert!(app.agent.cli_chat.active().running());
    frame(&ctx, &mut app, 400.0, vec![]);
    assert!(button_rect(&ctx, "CLI status").is_some(), "live line shown");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while app.agent.cli_chat.active().running() && std::time::Instant::now() < deadline {
        app.agent.cli_chat.poll(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let session = app.agent.cli_chat.active();
    let turn = &session.turns[0];
    assert_eq!(
        (turn.prompt.as_str(), turn.reply.as_str()),
        ("ping", "PONG")
    );
    assert_eq!(turn.outcome, Outcome::Done);
    assert_eq!(turn.steps, ["Read"]);
    assert_eq!(session.resume.as_deref(), Some("s1"));
    assert!(app.agent.cli_chat.sessions[0].turns[0].reply.is_empty());
    for _ in 0..3 {
        frame(&ctx, &mut app, 400.0, vec![]);
    }
    assert!(button_rect(&ctx, "CLI status").is_none(), "live line gone");
}

/// The person's enabled MCP servers go to CLI sessions through the credential-reading
/// connector, a disabled one does not, and `[cli_chat] mcp_servers = false` sends none.
#[test]
fn cli_sessions_get_the_enabled_mcp_servers_unless_turned_off() {
    let home = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    let spec = |enabled| tiny_core::config::McpServerSpec {
        command: "github-mcp".into(),
        enabled: Some(enabled),
        ..Default::default()
    };
    app.config.mcp.servers.insert("github".into(), spec(true));
    app.config.mcp.servers.insert("off".into(), spec(false));
    let mut unset = spec(true);
    unset.enabled = None;
    app.config.mcp.servers.insert("unset".into(), unset);
    let servers = app.cli_mcp_servers();
    assert_eq!(
        servers.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["github"]
    );
    assert!(servers[0].args.contains(&"--mcp-server".to_owned()));
    assert!(
        !servers[0].args.iter().any(|a| a.contains("github-mcp")),
        "no raw command"
    );
    app.config.cli_chat.mcp_servers = false;
    assert!(app.cli_mcp_servers().is_empty());
}

mod queue;
mod scroll;

/// The CLI's own token report ends the turn's footer: whole prompt, its cache figures, output,
/// and a cost only where the CLI states one; a Codex turn is the change since the last one.
#[test]
fn a_turns_footer_shows_the_tokens_and_cost_the_cli_reported() {
    use tiny_core::agent::cli::headless::tally::Span;
    use tiny_core::agent::cli::headless::{Report, Scope, Usage};
    let mut session = running(Provider::Claude);
    let usage = Usage {
        input: 36_177,
        cached: Some(14_527),
        cache_write: Some(21_648),
        output: 4,
        cost_usd: Some(0.0125),
    };
    session.apply(Event::Usage(Report {
        usage,
        scope: Scope::Turn,
        model: None,
        id: None,
    }));
    session.apply(Event::Finished {
        success: true,
        cancelled: false,
    });
    assert_eq!(session.turns[0].usage.usage(), Some((usage, Span::Turn)));
    let cached = [
        "36.2k in",
        "14.5k cached",
        "21.6k cache write",
        "2 uncached",
        "4 out",
        "40% hit",
    ];
    let mut priced = cached.to_vec();
    priced.push("≈$0.0125");
    assert_eq!(super::view::usage_parts(usage, Span::Turn, None), priced);
    let plain = Usage {
        input: 900,
        output: 3,
        ..Usage::default()
    };
    assert_eq!(
        super::view::usage_parts(plain, Span::Turn, None),
        ["900 in", "3 out"]
    );
    assert_eq!(
        super::view::usage_parts(plain, Span::Session, None),
        ["900 in this conversation", "3 out"]
    );
    // A plan sign-in pays no per-token price: the CLI's estimate is left out.
    let sign_in = Some(tiny_core::agent::cli::headless::Credential::SignIn);
    assert_eq!(super::view::usage_parts(usage, Span::Turn, sign_in), cached);
}

/// Codex counts the whole thread: the second turn of a conversation shows only its own tokens.
#[test]
fn a_codex_turn_is_the_change_of_the_threads_total() {
    use tiny_core::agent::cli::headless::{Report, Scope, Usage};
    let mut session = running(Provider::Codex);
    let thread = |input| {
        Event::Usage(Report {
            usage: Usage {
                input,
                ..Usage::default()
            },
            scope: Scope::Session,
            model: None,
            id: None,
        })
    };
    session.apply(thread(21_899));
    session.finish();
    // What `begin` starts the next turn with.
    let usage = tiny_core::agent::cli::headless::tally::Tally::after(Some(&session.turns[0].usage));
    session.turns.push(Turn {
        prompt: "again".into(),
        usage,
        ..Turn::default()
    });
    session.apply(thread(43_888));
    assert_eq!(session.turns[1].usage.usage().unwrap().0.input, 21_989);
}
