use std::path::PathBuf;
use std::sync::mpsc::channel;

use eframe::egui::Context;
use tiny_config::WorkspaceSpec;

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
    app.close_workspace_to_welcome();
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
    let _guard = start_listener(dir.path(), tx, Context::default());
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
