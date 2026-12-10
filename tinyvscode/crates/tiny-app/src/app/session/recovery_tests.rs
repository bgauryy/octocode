use crate::app::{App, Tab};
use crate::editor::files::Editor;
use std::{
    path::Path,
    time::{Duration, Instant},
};

fn fixture() -> (tempfile::TempDir, std::path::PathBuf) {
    let base =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/workspace-resume-tests");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::TempDir::new_in(base).unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir(&root).unwrap();
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(&root)
            .status()
            .unwrap()
            .success()
    );
    (dir, root.canonicalize().unwrap())
}
fn opened(app: &mut App) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.opening > 0 {
        assert!(Instant::now() < deadline, "restore did not complete");
        app.receive();
        std::thread::yield_now();
    }
}

#[test]
fn close_reopen_recovers_draft_and_caret_without_overwriting_external_edits() {
    let (fixture, root) = fixture();
    let home = fixture.path().join("home");
    let path = root.join("note.txt");
    std::fs::write(&path, "original").unwrap();
    let mut app = App::for_test(home.clone(), root.clone(), true);
    app.config.autosave_ms = 0;
    let mut editor = Editor::open(&path).unwrap();
    editor.text = "my unsaved text".into();
    editor.changed(Instant::now());
    editor.cursor = Some(4);
    editor.view.last_scroll_y = 80.0;
    let second_path = root.join("second.txt");
    std::fs::write(&second_path, "second file").unwrap();
    app.tabs = vec![
        Tab::Editor(editor),
        Tab::Editor(Editor::open(&second_path).unwrap()),
    ];
    app.ui_state.split_tab = Some(1);
    app.ui_state.split_ratio = 0.6;
    let key = app.workspace_spec.storage_key();
    let slot = super::writer::slot_for(
        &home,
        &app.workspace_spec,
        &app.saved_session,
        &app.saved_folder_terminals,
    );
    let released_slot = std::sync::Arc::downgrade(&slot);
    drop(slot);
    app.checkpoint_and_close_workspace(&key, false);
    crate::app::workspace::persistence::wait(&app.home);
    app.poll_workspace_close();
    assert!(
        released_slot.upgrade().is_none(),
        "closed workspaces must release cached draft allocations"
    );
    assert!(
        app.parked_workspaces.is_empty(),
        "acknowledged close releases the UI slot"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
    drop(app);
    std::fs::write(&path, "external change with different length").unwrap();
    let mut app = App::for_test(home, root, true);
    opened(&mut app);
    app.activate_restored();
    assert_eq!(app.ui_state.split_tab, Some(1));
    assert!((app.ui_state.split_ratio - 0.6).abs() < f32::EPSILON);
    let Tab::Editor(editor) = &mut app.tabs[0] else {
        panic!("editor restored")
    };
    assert_eq!(editor.text, "my unsaved text");
    assert_eq!(editor.cursor, Some(4));
    assert_eq!(editor.view.restore_scroll_y, Some(80.0));
    assert!(editor.dirty && editor.disk_changed);
    assert!(editor.save(false).is_err());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "external change with different length"
    );
}

#[test]
fn failed_checkpoint_keeps_the_workspace_and_its_unsaved_text() {
    let (fixture, root) = fixture();
    let path = root.join("note.txt");
    std::fs::write(&path, "disk").unwrap();
    let mut app = App::for_test(fixture.path().join("home"), root, true);
    app.config.autosave_ms = 0;
    let mut editor = Editor::open(&path).unwrap();
    editor.text = "unsaved".into();
    editor.changed(Instant::now());
    app.tabs = vec![Tab::Editor(editor)];
    // A competing window published a different checkpoint after our baseline was read.
    let other = tiny_core::config::Session {
        side_view: "other-window".into(),
        ..Default::default()
    };
    app.store
        .as_ref()
        .unwrap()
        .save_workspace_session(&app.workspace_spec, &other)
        .unwrap();
    let key = app.workspace_spec.storage_key();
    app.checkpoint_and_close_workspace(&key, true);
    crate::app::workspace::persistence::wait(&app.home);
    app.poll_workspace_close();
    assert_eq!(app.parked_workspaces.len(), 1);
    let Tab::Editor(editor) = &app.parked_workspaces[0].tabs[0] else {
        panic!("editor retained")
    };
    assert_eq!(editor.text, "unsaved");
    assert!(editor.dirty);
}

#[test]
fn switching_during_file_open_preserves_the_result_for_its_workspace() {
    let (fixture, root) = fixture();
    let path = root.join("pending.txt");
    std::fs::write(&path, "belongs to the first workspace").unwrap();
    let mut app = App::for_test(fixture.path().join("home"), root, true);
    let original = app.workspace_spec.clone();
    app.open_text(&path, None, true);
    app.switch_workspace(tiny_core::config::WorkspaceSpec::NoWorkspace);
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.parked_workspaces[0].pending_opened.is_empty() {
        assert!(Instant::now() < deadline);
        app.receive();
        std::thread::yield_now();
    }
    assert!(
        !app.tabs
            .iter()
            .any(|tab| tab.path() == Some(path.as_path()))
    );
    app.switch_workspace(original);
    opened(&mut app);
    assert!(
        app.tabs
            .iter()
            .any(|tab| tab.path() == Some(path.as_path()))
    );
}
