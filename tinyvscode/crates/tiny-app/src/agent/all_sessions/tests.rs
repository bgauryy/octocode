use super::Action;
use super::model::{Group, Row, Status, Target, grouped};
use crate::agent::cli_chat::Session;
use crate::app::App;
use crate::shell::smoke::button_rect;
use tiny_core::agent::cli::headless::Provider;

fn row(target: Target, title: &str, status: Status, updated: u64, archived: bool) -> Row {
    Row {
        target,
        icon: "",
        title: title.into(),
        kind: "CLI",
        source: "Claude Code".into(),
        status,
        detail: String::new(),
        updated,
        archived,
    }
}

/// A click the owner refuses keeps the list open instead of showing another chat.
#[test]
fn refused_opens_keep_the_list_open() {
    let (home, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    app.agent.all_sessions.open = true;
    app.apply_session_action(Action::Open(Target::Cli(u64::MAX)));
    assert!(
        app.agent.all_sessions.open,
        "a closed CLI tab opens nothing"
    );
    app.agent.acp.active_slot = 1;
    app.apply_session_action(Action::Open(Target::Agent {
        profile: None,
        generation: Some(u64::MAX),
    }));
    assert!(
        app.agent.all_sessions.open,
        "a refused chat switch shows nothing"
    );
}

fn titles(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|r| r.title.as_str()).collect()
}

/// V1: what waits for the person, then what runs, then the rest; saved conversations newest
/// first with the provider's history link last; archived apart.
#[test]
fn rows_group_open_first_by_urgency_then_recent_then_archived() {
    let agent = |generation| Target::Agent {
        profile: None,
        generation: Some(generation),
    };
    let rows = vec![
        row(Target::Cli(1), "ready cli", Status::Idle, 50, false),
        row(Target::Cli(2), "running cli", Status::Running, 10, false),
        row(agent(7), "approve me", Status::NeedsDecision, 0, false),
        row(Target::Saved("a".into()), "older", Status::Saved, 5, false),
        row(Target::AgentHistory, "history", Status::Saved, 0, false),
        row(Target::Saved("b".into()), "newer", Status::Saved, 9, false),
        row(Target::Saved("c".into()), "gone", Status::Saved, 3, true),
    ];
    let groups = grouped(rows.clone(), "");
    let names: Vec<_> = groups.iter().map(|(g, _)| *g).collect();
    assert_eq!(names, [Group::Open, Group::Recent, Group::Archived]);
    assert_eq!(
        titles(&groups[0].1),
        ["approve me", "running cli", "ready cli"]
    );
    assert_eq!(titles(&groups[1].1), ["newer", "older", "history"]);
    assert_eq!(titles(&groups[2].1), ["gone"]);
    let only = grouped(rows, "  NEWER ");
    assert_eq!(only.len(), 1);
    assert_eq!(titles(&only[0].1), ["newer"]);
}

fn frame(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) {
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 700.0));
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

#[track_caller]
fn click(ctx: &egui::Context, app: &mut App, label: &str) {
    frame(ctx, app, vec![]);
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
        frame(ctx, app, events);
    }
}

fn finished(id: u64, provider: Provider, prompt: &str) -> Session {
    let mut session = Session::new(id, provider);
    session.turns.push(crate::agent::cli_chat::session::Turn {
        prompt: prompt.into(),
        reply: "done".into(),
        outcome: crate::agent::cli_chat::Outcome::Done,
        ..Default::default()
    });
    session
}

#[track_caller]
fn loaded(app: &mut App) {
    let ctx = app.ctx.clone();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !app
        .agent
        .cli_chat
        .history
        .as_ref()
        .is_some_and(|h| h.loaded)
    {
        assert!(std::time::Instant::now() < deadline, "history never loaded");
        let _ = app.agent.cli_chat.poll_slice(&ctx, 8);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// V5: the toggle opens the list over the CLI side; the arrow archives a conversation and
/// restores it; a row click shows its session; delete removes it from the store.
#[test]
fn sessions_list_archives_restores_opens_and_deletes_by_click() {
    let (home, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    app.agent.cli_chat.open = true;
    app.agent.cli_chat.sessions = vec![
        finished(10, Provider::Claude, "fix the parser"),
        finished(11, Provider::Codex, "write the docs"),
    ];
    app.attach_cli_history();
    loaded(&mut app);
    for at in 0..2 {
        app.agent.cli_chat.record(at);
    }
    let ctx = tiny_ui::typeface::test_context();
    click(&ctx, &mut app, "Sessions");
    assert!(app.agent.all_sessions.open);
    frame(&ctx, &mut app, vec![]);
    assert!(
        button_rect(&ctx, "CLI composer").is_none(),
        "the list stands in for the chat"
    );
    click(&ctx, &mut app, "Archive:fix the parser");
    assert_eq!(
        app.agent.cli_chat.sessions.len(),
        1,
        "archiving closed its idle tab"
    );
    // Smoke click targets remain available for two frames after their last draw.
    for _ in 0..2 {
        frame(&ctx, &mut app, vec![]);
    }
    assert!(
        button_rect(&ctx, "session-row:fix the parser").is_none(),
        "archive starts folded"
    );
    click(&ctx, &mut app, "Archived sessions");
    click(&ctx, &mut app, "Restore:fix the parser");
    let entry = |app: &App| {
        let history = app.agent.cli_chat.history.as_ref().unwrap();
        history
            .entries
            .iter()
            .find(|e| e.title == "fix the parser")
            .cloned()
            .unwrap()
    };
    assert!(!entry(&app).archived);
    click(&ctx, &mut app, "session-row:fix the parser");
    assert!(
        !app.agent.all_sessions.open,
        "opening a row closes the list"
    );
    assert_eq!(app.agent.cli_chat.active().title(40), "fix the parser");
    assert_eq!(app.agent.cli_chat.active().provider, Provider::Claude);
    assert_eq!(
        app.agent.cli_chat.active().turns.len(),
        1,
        "its turns came back"
    );
    let id = entry(&app).id;
    app.apply_session_action(Action::Delete(id.clone()));
    app.agent.cli_chat.history.as_mut().unwrap().flush();
    let store = app.store.clone().unwrap();
    let saved = store.cli_history(root.path()).unwrap();
    assert!(saved.iter().all(|e| e.id != id), "deleted from the store");
    assert_eq!(saved.len(), 1);
}

#[test]
fn archiving_without_a_history_store_keeps_the_open_conversation() {
    let (home, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    app.agent.cli_chat.sessions = vec![finished(10, Provider::Claude, "fix the parser")];
    app.apply_session_action(Action::Archive(Target::Cli(10), true));
    assert_eq!(
        app.agent.cli_chat.active().turns[0].prompt,
        "fix the parser"
    );
}

mod parallel;
