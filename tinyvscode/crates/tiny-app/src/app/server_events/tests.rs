use super::*;
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use std::sync::{Arc, mpsc};
use std::time::Duration;

fn fixture() -> (tempfile::TempDir, App) {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/lsp-event-ui");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let mut app = App::for_test(dir.path().join("home"), dir.path().to_owned(), true);
    app.lsp
        .starting
        .insert(super::super::servers::ServerId::of("fixture"), 7);
    (dir, app)
}

fn frame(app: &mut App, events: Vec<Event>) {
    let ctx = app.ctx.clone();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0))),
            events,
            ..Default::default()
        },
        |ui| app.show_toasts(ui.ctx()),
    );
    output.textures_delta.clear();
    app.answer_notifications();
}

#[test]
fn clicking_a_server_action_returns_the_original_action_and_cleanup_removes_progress() {
    let (dir, mut app) = fixture();
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tiny-lsp/tests/fixtures/ui_events.py");
    let command = tiny_core::lsp::join_command(&[
        "/usr/bin/python3".into(),
        script.to_string_lossy().into_owned(),
    ]);
    let (tx, rx) = mpsc::channel();
    let _server = tiny_core::lsp::Server::start_roots_with_events(
        &command,
        dir.path(),
        &[],
        Box::new(|_, _, _| {}),
        Some(Arc::new(move |event| {
            let _ = tx.send(event);
        })),
    )
    .unwrap();
    for _ in 0..4 {
        app.on_server_event(7, rx.recv_timeout(Duration::from_secs(5)).unwrap());
    }
    assert_eq!(app.lsp.actions.len(), 1);
    assert_eq!(app.lsp.progress.len(), 1);
    assert!(
        app.notifications
            .center
            .history()
            .any(|r| r.notification.title == "Server startup output")
    );
    assert!(
        !app.notifications
            .center
            .visible()
            .any(|n| n.title == "Server startup output")
    );
    frame(&mut app, vec![]);
    frame(&mut app, vec![]);
    let rect = crate::shell::smoke::button_rect(&app.ctx, "Run LSP action")
        .expect("server action is visible");
    for pressed in [true, false] {
        frame(
            &mut app,
            vec![
                Event::PointerMoved(rect.center()),
                Event::PointerButton {
                    pos: rect.center(),
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    let accepted = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(accepted.params["message"], "LSP action accepted");
    assert!(app.lsp.actions.is_empty());
    app.clear_server_events(7);
    assert!(app.lsp.progress.is_empty());
    assert!(
        !app.notifications
            .center
            .visible()
            .any(|n| n.key.starts_with("lsp.progress."))
    );
}

#[test]
fn stale_events_and_mismatched_document_versions_are_rejected() {
    let (dir, mut app) = fixture();
    let inbox = EventInbox::default();
    inbox.push(ServerEvent {
        method: "window/showMessage".into(),
        params: json!({"message":"stale"}),
        reply: None,
        cancel: None,
    });
    app.on_server_events(8, &inbox);
    assert!(
        !app.notifications
            .center
            .history()
            .any(|r| r.notification.title == "stale")
    );
    let path = dir.path().join("a.rs");
    std::fs::write(&path, "fn demo() {}\n").unwrap();
    let editor = crate::editor::files::Editor::open(&path).unwrap();
    let revision = editor.revision;
    app.tabs.push(Tab::Editor(editor));
    app.lsp.synced.insert(path.clone(), (7, revision, 4));
    let mut edit = json!({"documentChanges":[{"textDocument":{"uri":tiny_core::lsp::uri(&path),"version":4},"edits":[]}]});
    assert!(app.server_edit_versions_match(7, &edit));
    assert!(!app.server_edit_versions_match(8, &edit));
    edit["documentChanges"][0]["textDocument"]["version"] = json!(3);
    assert!(!app.server_edit_versions_match(7, &edit));
}

#[test]
fn navigation_refuses_a_missing_file_without_reporting_success() {
    let (dir, mut app) = fixture();
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tiny-lsp/tests/fixtures/ui_events.py");
    let traffic = dir.path().join("traffic.jsonl");
    let command = tiny_core::lsp::join_command(&[
        "/usr/bin/python3".into(),
        script.to_string_lossy().into_owned(),
        traffic.to_string_lossy().into_owned(),
    ]);
    let (tx, rx) = mpsc::channel();
    let mut server = tiny_core::lsp::Server::start_roots_with_events(
        &command,
        dir.path(),
        &[],
        Box::new(|_, _, _| {}),
        Some(Arc::new(move |event| {
            let _ = tx.send(event);
        })),
    )
    .unwrap();
    let missing = dir.path().join("missing.rs");
    server.open(&missing, "rust", "fn demo() {}").unwrap();
    for _ in 0..4 {
        let mut event = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if event.method == "window/showMessageRequest" {
            event
                .reply
                .take()
                .unwrap()
                .answer(json!({"title":"Run LSP action"}));
        }
    }
    let _accepted = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let mut event = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(event.method, "window/showDocument");
    app.open_server_document(7, &event.params, event.reply.take().unwrap());
    assert!(
        app.lsp.navigation.is_empty(),
        "missing paths are refused before reading"
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        app.receive();
        let recorded = std::fs::read_to_string(&traffic).unwrap();
        if recorded
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|m| m["id"] == "open" && m["result"]["success"] == false)
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "missing-file refusal reached server"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(app.lsp.navigation.is_empty());
}
