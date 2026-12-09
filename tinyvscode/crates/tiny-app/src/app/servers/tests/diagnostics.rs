//! Problems are shown only from a server the window still has, and never older than those
//! shown for the same document.

use tempfile::TempDir;

use crate::app::App;
use crate::app::servers::ServerId;

fn problem(message: &str) -> tiny_core::lsp::Diagnostic {
    tiny_core::lsp::Diagnostic {
        line: 1,
        column: 1,
        end_line: 1,
        end_column: 2,
        severity: tiny_core::lsp::Severity::Error,
        message: message.to_owned(),
    }
}

fn shown(app: &App, path: &std::path::Path) -> Vec<String> {
    app.lsp_diagnostics
        .get(path)
        .map(|problems| problems.iter().map(|p| p.message.clone()).collect())
        .unwrap_or_default()
}

#[test]
fn problems_from_an_older_document_or_a_replaced_server_are_dropped() {
    let dir = TempDir::new().unwrap();
    let (root, home) = (dir.path().join("ws"), dir.path().join("home"));
    std::fs::create_dir_all(&root).unwrap();
    let mut app = App::for_test(home, root.clone(), true);
    // Generation 1 was replaced by generation 2, which is starting.
    app.lsp.starting.insert(ServerId::of("server --a"), 2);
    let (open, closed) = (root.join("a.ts"), root.join("closed.ts"));

    app.on_diagnostics(2, open.clone(), Some(3), vec![problem("v3")]);
    app.on_diagnostics(2, open.clone(), Some(2), vec![problem("v2")]);
    assert_eq!(shown(&app, &open), ["v3"], "the newer set survives");
    assert_eq!(app.diagnostics.get(&open).map(|v| v.len()), Some(1));

    app.on_diagnostics(1, open.clone(), Some(9), vec![problem("late")]);
    app.on_diagnostics(1, closed.clone(), None, vec![problem("late")]);
    assert_eq!(
        shown(&app, &open),
        ["v3"],
        "a replaced server's late report"
    );
    assert!(shown(&app, &closed).is_empty());

    // A workspace report for a file that is not open names no version.
    app.on_diagnostics(2, closed.clone(), None, vec![problem("scan")]);
    assert_eq!(shown(&app, &closed), ["scan"]);
    app.on_diagnostics(2, closed.clone(), None, vec![problem("rescan")]);
    assert_eq!(shown(&app, &closed), ["rescan"]);

    // The same version again, and a newer one that clears.
    app.on_diagnostics(2, open.clone(), Some(3), vec![problem("v3 again")]);
    assert_eq!(shown(&app, &open), ["v3 again"]);
    app.on_diagnostics(2, open.clone(), Some(4), Vec::new());
    assert!(shown(&app, &open).is_empty());
    assert!(!app.diagnostics.contains_key(&open));
    app.on_diagnostics(2, open.clone(), Some(3), vec![problem("v3 late")]);
    assert!(shown(&app, &open).is_empty(), "cleared by a newer version");
}

#[test]
fn a_server_identity_is_its_command_words() {
    assert_eq!(ServerId::of("ls --stdio"), ServerId::of("ls   --stdio"));
    assert_eq!(ServerId::of("ls 'a b'"), ServerId::of("ls \"a b\""));
    assert_ne!(ServerId::of("ls --stdio"), ServerId::of("ls --stdio --x"));
    assert_eq!(ServerId::of("/opt/bin/ls --stdio").to_string(), "ls");
    // The line it starts with splits back into the same words.
    let id = ServerId::of("ls 'a b' --c=\"d e\"");
    assert_eq!(ServerId::of(&id.command()), id);
}

#[test]
fn a_late_report_from_an_earlier_open_stays_dropped_after_reopen() {
    let dir = TempDir::new().unwrap();
    let (root, home) = (dir.path().join("ws"), dir.path().join("home"));
    std::fs::create_dir_all(&root).unwrap();
    let mut app = App::for_test(home, root.clone(), true);
    let server = ServerId::of("server");
    app.lsp.starting.insert(server.clone(), 1);
    let path = root.join("a.ts");
    app.lsp.sent(&path, server.clone());
    app.on_diagnostics(1, path.clone(), Some(7), vec![problem("v7")]);
    // Closed, then opened again: the server keeps counting up (tiny-lsp opens it as v8).
    app.lsp_close(&path);
    app.lsp.sent(&path, server);
    // A report about the earlier open's v6, arriving late.
    app.on_diagnostics(1, path.clone(), Some(6), vec![problem("late v6")]);
    assert_eq!(shown(&app, &path), ["v7"], "the late report is dropped");
    app.on_diagnostics(1, path.clone(), Some(8), vec![problem("reopened")]);
    assert_eq!(shown(&app, &path), ["reopened"]);
    app.on_diagnostics(1, path.clone(), Some(7), vec![problem("late v7")]);
    assert_eq!(shown(&app, &path), ["reopened"], "older than the reopen");
}

#[test]
fn merged_diagnostics_share_arc_with_open_editor_and_noop_reconcile_skips_resync() {
    use std::sync::Arc;
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-app-tests");
    std::fs::create_dir_all(&base).unwrap();
    let dir = TempDir::new_in(&base).unwrap();
    let (root, home) = (dir.path().join("ws"), dir.path().join("home"));
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("main.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap();

    let mut app = App::for_test(home, root, true);
    app.open_text(&file, None, true);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while app.tabs.is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
        app.receive();
    }
    app.on_plugin_diagnostics(
        "radar".to_owned(),
        Some(file.clone()),
        vec![problem("plugin-fixme")],
    );

    let map_arc = app.diagnostics.get(&file).expect("diagnostics stored");
    let crate::app::Tab::Editor(ed) = &app.tabs[0] else {
        panic!("expected editor tab");
    };
    assert!(
        Arc::ptr_eq(map_arc, ed.view.lsp.shared_diagnostics()),
        "merged diagnostics must share one Arc allocation between App and Editor"
    );

    // No-op reconcile with unconfigured server leaves document table empty without starting anything.
    app.reconcile_lsp();
    assert!(app.lsp.documents.is_empty());
}
