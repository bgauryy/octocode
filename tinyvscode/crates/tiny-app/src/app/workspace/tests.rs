use std::fmt::Write;
use std::path::PathBuf;
use std::sync::mpsc::channel;

use tiny_core::config::WorkspaceSpec;

mod parallel_isolation;
mod profile_bench;
#[path = "tests_evict.rs"]
mod tests_evict;
mod window_title;

use super::handoff::{start_listener, try_handoff_to_existing_window};
use super::{JumpEntry, JumpHistory, MAX_JUMP_ENTRIES};
use crate::app::{App, Msg, Tab};

#[test]
fn jump_history_steps_back_and_forward_across_workspaces_and_caps_depth() {
    let mut hist = JumpHistory::default();
    assert!(!hist.can_go_back());
    assert!(!hist.can_go_forward());

    let ws_a = WorkspaceSpec::SingleFolder("/work/a".into());
    let ws_b = WorkspaceSpec::SingleFolder("/work/b".into());
    let loc1 = JumpEntry {
        spec: ws_a.clone(),
        path: PathBuf::from("/work/a/src/lib.rs"),
        line: 10,
    };
    let loc2 = JumpEntry {
        spec: ws_b.clone(),
        path: PathBuf::from("/work/b/src/main.rs"),
        line: 42,
    };
    let loc3 = JumpEntry {
        spec: ws_b,
        path: PathBuf::from("/work/b/src/util.rs"),
        line: 5,
    };

    hist.record(loc1.clone());
    hist.record(loc1.clone()); // duplicate ignored
    hist.record(loc2.clone());
    assert!(hist.can_go_back());

    let back1 = hist.step_back(Some(loc3.clone())).unwrap();
    assert_eq!(back1, loc2);
    assert!(hist.can_go_forward());

    let back2 = hist.step_back(Some(back1)).unwrap();
    assert_eq!(back2, loc1);
    assert!(!hist.can_go_back());

    let fwd1 = hist.step_forward(Some(back2)).unwrap();
    assert_eq!(fwd1, loc2);

    // Cap enforcement
    for i in 0..(MAX_JUMP_ENTRIES + 10) {
        hist.record(JumpEntry {
            spec: ws_a.clone(),
            path: PathBuf::from(format!("/work/a/{i}.rs")),
            line: 1,
        });
    }
    let mut count = 0usize;
    while hist.step_back(None).is_some() {
        count += 1;
    }
    assert_eq!(count, MAX_JUMP_ENTRIES);
}

#[test]
fn switch_workspace_parks_warm_state_and_restores_in_place_without_losing_tabs() {
    let home = tempfile::TempDir::new().unwrap();
    let dir_a = tempfile::TempDir::new().unwrap();
    let dir_b = tempfile::TempDir::new().unwrap();
    std::fs::write(dir_a.path().join("alpha.txt"), "hello alpha\n").unwrap();
    std::fs::write(dir_b.path().join("beta.txt"), "hello beta\n").unwrap();

    let mut app = App::for_test(home.path().to_path_buf(), dir_a.path().to_path_buf(), true);
    app.open_tab(Tab::Output {
        title: "Build A".into(),
        text: "running dev server".into(),
    });
    assert_eq!(app.tabs.len(), 1);
    assert!(app.parked_summaries().is_empty());

    // Switch A -> B: A parks into Warm
    let spec_b = WorkspaceSpec::from_open_target(dir_b.path()).unwrap();
    app.switch_workspace(spec_b.clone());
    assert_eq!(app.workspace_spec.storage_key(), spec_b.storage_key());
    assert_eq!(app.parked_summaries().len(), 1);
    assert_eq!(app.tabs.len(), 0);

    // Switch B -> Welcome: both A and B are Warm, Welcome tab is shown
    let closing_key = app.workspace_spec.storage_key();
    app.close_workspace_to_welcome();
    assert_eq!(
        app.ui_state.workspace_close.take(),
        Some(closing_key.clone())
    );
    app.keep_workspace_running(&closing_key);
    assert!(app.workspace_spec.is_empty());
    assert!(matches!(app.tabs.as_slice(), [Tab::Welcome]));
    assert_eq!(app.parked_summaries().len(), 2);

    // Switch Welcome -> A: A's exact Output tab comes back immediately from Warm!
    let spec_a = WorkspaceSpec::from_open_target(dir_a.path()).unwrap();
    app.switch_workspace(spec_a);
    assert_eq!(app.tabs.len(), 1);
    assert!(matches!(&app.tabs[0], Tab::Output { title, .. } if title == "Build A"));
}

#[test]
fn multi_root_enforces_per_folder_trust_and_confinement() {
    let home = tempfile::TempDir::new().unwrap();
    let trusted_root = tempfile::TempDir::new().unwrap();
    let untrusted_root = tempfile::TempDir::new().unwrap();
    let outside_root = tempfile::TempDir::new().unwrap();

    let mut app = App::for_test(
        home.path().to_path_buf(),
        trusted_root.path().to_path_buf(),
        true,
    );
    if let Some(store) = &app.store {
        store.trust(trusted_root.path()).unwrap();
    }
    app.restricted = false;

    app.add_folder_to_workspace(untrusted_root.path());
    assert_eq!(app.all_workspace_roots().len(), 2);

    let canonical_trusted = std::fs::canonicalize(trusted_root.path()).unwrap();
    let canonical_untrusted = std::fs::canonicalize(untrusted_root.path()).unwrap();

    // Trusted root is unrestricted; untrusted second root stays restricted!
    assert_eq!(
        app.owning_root(&canonical_trusted.join("a.rs")),
        Some((canonical_trusted.as_path(), false))
    );
    assert_eq!(
        app.owning_root(&canonical_untrusted.join("b.rs")),
        Some((canonical_untrusted.as_path(), true))
    );
    assert_eq!(app.owning_root(&outside_root.path().join("evil.rs")), None);
}

#[cfg(unix)]
#[test]
fn reuse_window_handoff_delivers_open_request_over_private_socket() {
    let dir = tempfile::TempDir::new().unwrap();
    let target_folder = dir.path().join("target-proj");
    std::fs::create_dir_all(&target_folder).unwrap();

    let (tx, rx) = channel();
    let _guard = start_listener(dir.path(), tx, tiny_ui::typeface::test_context());
    assert!(try_handoff_to_existing_window(
        dir.path(),
        Some(&target_folder),
        true
    ));
    let msg = rx
        .recv_timeout(std::time::Duration::from_secs(1))
        .expect("handoff message should arrive");
    match msg {
        Msg::HandoffOpen { target, trust } => {
            assert_eq!(target.as_deref(), Some(target_folder.as_path()));
            assert!(trust);
        }
        _ => panic!("unexpected message variant"),
    }
}

#[test]
fn viewer_goto_line_and_split_pane_jump_navigation() {
    let home = tempfile::TempDir::new().unwrap();
    let root = tempfile::TempDir::new().unwrap();
    let small = root.path().join("small.rs");
    std::fs::write(&small, "pub fn small_fn() {}\n").unwrap();

    let big = root.path().join("big.rs");
    let mut big_text = String::new();
    let mut idx = 1usize;
    while big_text.len() <= usize::try_from(crate::editor::files::MAX_EDITOR_BYTES).unwrap() {
        let _ = writeln!(
            big_text,
            "pub fn gen_{idx}(v: usize) -> usize {{ v + {idx} }}"
        );
        idx += 1;
    }
    std::fs::write(&big, &big_text).unwrap();

    let mut app = App::for_test(home.path().to_path_buf(), root.path().to_path_buf(), true);
    let crate::editor::files::Opened::Editor(ed) =
        crate::editor::files::open(&small, None).unwrap()
    else {
        panic!("small.rs should open in Editor");
    };
    let crate::editor::files::Opened::Viewer(viewer) =
        crate::editor::files::open(&big, None).unwrap()
    else {
        panic!("big.rs should open in Viewer");
    };

    app.open_tab(Tab::Editor(*ed));
    app.open_tab(Tab::Viewer(viewer));
    // Focus pane 1 on Viewer while active_tab is 0 (Split Editor mode)
    app.active_tab = 0;
    app.ui_state.split_tab = Some(1);
    app.ui_state.focused_pane = 1;

    // 1. current_jump_entry() tracks the focused Viewer tab on pane 1
    let initial = app
        .current_jump_entry()
        .expect("Viewer tab must produce a JumpEntry");
    assert_eq!(initial.path, big);
    assert_eq!(initial.line, 1);

    // 2. GotoLineCol jumps the focused Viewer tab, selects the target line, and records JumpHistory
    app.actions.push(crate::app::Action::GotoLineCol {
        line: 420,
        column: 1,
    });
    app.run_actions();

    let Tab::Viewer(v) = &app.tabs[1] else {
        panic!("tab 1 is Viewer");
    };
    assert_eq!(v.scroll_to_line, Some(420));
    assert_eq!(v.selected_range(), Some(419..=419));
    assert!(app.jump_history.can_go_back());
    let after = app.current_jump_entry().unwrap();
    assert_eq!(after.line, 420);
}

#[cfg(unix)]
#[test]
fn parked_workspace_terminal_exit_clamps_active_index_and_eviction_persists_terminals() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let home = tempfile::TempDir::new().unwrap();
    let ws_a = tempfile::TempDir::new().unwrap();
    let ws_b = tempfile::TempDir::new().unwrap();
    let (store_inner, _) = tiny_core::config::Store::open(home.path()).unwrap();
    let store = Arc::new(store_inner);
    store.trust(ws_a.path()).unwrap();
    store.trust(ws_b.path()).unwrap();

    let mut app = App::for_test(home.path().to_path_buf(), ws_a.path().to_path_buf(), true);
    app.config.shell = Some("/bin/sh".into());
    app.store = Some(Arc::clone(&store));

    // Open two shells in Workspace A: shell 0 stays alive, shell 1 is active (`active_terminal = 1`)
    // and exits while Workspace A is parked in the background.
    app.new_terminal(Some("keep-alive".into()), None);
    app.new_terminal(Some("short-lived".into()), Some("exit".into()));
    assert_eq!(app.terminals.len(), 2);
    assert_eq!(app.active_terminal, 1);
    let survivor_id = app.terminals[0].id;

    // Switch to Workspace B while shell 1 is exiting in Workspace A.
    let spec_a = app.workspace_spec.clone();
    let spec_b = WorkspaceSpec::SingleFolder(ws_b.path().canonicalize().unwrap());
    app.switch_workspace(spec_b);

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.pump_parked_terminals();
        if app.parked_workspaces[0].terminals.len() == 1 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "short-lived parked shell did not exit"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(
        app.parked_workspaces[0].active_terminal, 0,
        "parked active_terminal must clamp in-bounds when active background shell exits"
    );

    // Persist parked workspaces (as on eviction / exit) and verify store reflects the survivor!
    app.persist_parked_workspaces();
    let saved_ft = store
        .folder_terminals(&ws_a.path().canonicalize().unwrap())
        .unwrap()
        .expect("parked terminals must be persisted");
    assert_eq!(saved_ft.tabs.len(), 1);
    assert_eq!(saved_ft.tabs[0].id, survivor_id);
    assert_eq!(saved_ft.active, 0);

    // Switch back to Workspace A and ensure active_terminal is valid (`0`).
    app.switch_workspace(spec_a);
    assert_eq!(app.terminals.len(), 1);
    assert_eq!(app.active_terminal, 0);
    app.force_close_terminal(0);
}

#[test]
fn tool_location_places_the_caret_on_new_and_existing_editor_tabs() {
    let home = tempfile::TempDir::new().unwrap();
    let root = tempfile::TempDir::new().unwrap();
    let mut app = App::for_test(home.path().into(), root.path().into(), true);
    for (name, lines, targets) in [("small.txt", 9, [7, 3]), ("window.txt", 4000, [3200, 2700])] {
        let path = root.path().join(name);
        std::fs::write(&path, "é🦀\n".repeat(lines)).unwrap();
        // A tool target may arrive while a background tab restore is still reading.
        app.open_text(&path, None, false);
        for line in targets {
            app.actions
                .push(crate::app::Action::OpenFileAt(path.clone(), line));
            app.run_actions();
            while app.opening > 0 {
                let msg = app
                    .rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                app.take(msg);
            }
            let Tab::Editor(editor) = &mut app.tabs[app.active_tab] else {
                panic!("expected file in editor");
            };
            assert_eq!(editor.path, path);
            let expected = editor.buf.line_start_offsets((line - 1) as usize).1;
            assert_eq!(editor.cursor, Some(expected), "open {name}:{line}");
            let mut output = app.ctx.run_ui(egui::RawInput::default(), |ui| {
                crate::editor::view::show(ui, editor);
            });
            output.textures_delta.clear();
            let state = egui::text_edit::TextEditState::load(&app.ctx, editor.view.widget.unwrap())
                .unwrap();
            let caret = state.cursor.char_range().unwrap();
            assert!(caret.is_empty());
            assert_eq!(
                usize::from(caret.primary.index) + editor.view.sel_offset,
                expected
            );
            assert_eq!(editor.cursor, Some(expected));
            app.open_text(&path, None, true);
            assert_eq!(app.current_jump_entry().unwrap().line, line);
        }
    }
}
