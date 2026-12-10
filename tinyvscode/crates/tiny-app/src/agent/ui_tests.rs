use super::*;

#[test]
fn open_tab_agent_write_rejects_over_16_mib_without_mutating_buffer() {
    let home = tempfile::TempDir::new().unwrap();
    let ws = tempfile::TempDir::new().unwrap();
    let file = ws.path().join("lib.rs");
    std::fs::write(&file, "pub fn ok() {}\n").unwrap();

    let mut app = App::for_test(home.path().to_path_buf(), ws.path().to_path_buf(), true);
    app.open_text(&file, None, true);
    super::super::revert::tests::pump_until(&mut app, |a| !a.tabs.is_empty());
    assert_eq!(app.tabs.len(), 1);

    let oversized =
        "x".repeat(usize::try_from(crate::editor::files::MAX_EDITOR_BYTES).unwrap() + 1);
    let (reply, rx) = std::sync::mpsc::channel();
    handle_call(
        &mut app,
        Call::Write {
            full: file.clone(),
            shown: "lib.rs".into(),
            content: oversized,
            expected_revision: None,
            reply,
        },
    );
    let err = rx
        .recv()
        .unwrap()
        .expect("matched open tab")
        .unwrap_err()
        .to_string();
    assert!(err.contains("16 MiB"), "unexpected error: {err}");
    let Tab::Editor(ed) = &app.tabs[0] else {
        panic!("expected editor tab");
    };
    assert_eq!(ed.text, "pub fn ok() {}\n");
    assert!(!ed.dirty);
}
