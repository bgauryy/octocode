use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use tiny_core::config::{SessionTab, Store};

use super::*;

fn sample_session(tab_name: &str) -> Session {
    Session {
        tabs: vec![SessionTab::Editor(PathBuf::from(tab_name))],
        active_tab: 0,
        ..Session::default()
    }
}

#[test]
fn delayed_commit_coalesces_newer_snapshots_and_flush_on_exit_wins_deterministically() {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Arc::new(Store::open(dir.path()).unwrap().0);
    let root = dir.path().join("ws");
    std::fs::create_dir_all(&root).unwrap();
    let spec = WorkspaceSpec::SingleFolder(root.clone());
    let slot = slot_for(
        dir.path(),
        &spec,
        &Session::default(),
        &FolderTerminals::default(),
    );

    let s1 = sample_session("older.rs");
    let s2 = sample_session("middle.rs");
    let s3 = sample_session("latest_on_exit.rs");

    assert!(slot.enqueue(SavePayload {
        spec: spec.clone(),
        root: root.clone(),
        session: Some(s1),
        terms: None,
    }));

    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let commits = Arc::new(AtomicUsize::new(0));
    let slot_bg = Arc::clone(&slot);
    let store_bg = Arc::clone(&store);
    let entered_bg = Arc::clone(&entered);
    let release_bg = Arc::clone(&release);
    let commits_bg = Arc::clone(&commits);

    let bg = std::thread::spawn(move || {
        slot_bg
            .drain_with(|job, ws, wt| {
                let n = commits_bg.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    entered_bg.wait();
                    release_bg.wait();
                }
                persist_to_store(&slot_bg, &store_bg, job, ws, wt)
            })
            .unwrap();
    });

    entered.wait();
    assert!(!slot.enqueue(SavePayload {
        spec: spec.clone(),
        root: root.clone(),
        session: Some(s2),
        terms: None,
    }));

    let slot_exit = Arc::clone(&slot);
    let store_exit = Arc::clone(&store);
    let spec_exit = spec.clone();
    let root_exit = root.clone();
    let s3_expected = s3.clone();
    let exit_thread = std::thread::spawn(move || {
        slot_exit
            .flush_sync_with(
                SavePayload {
                    spec: spec_exit,
                    root: root_exit,
                    session: Some(s3_expected),
                    terms: None,
                },
                |job, ws, wt| persist_to_store(&slot_exit, &store_exit, job, ws, wt),
            )
            .unwrap();
    });

    release.wait();
    bg.join().unwrap();
    exit_thread.join().unwrap();

    let reopened = store.workspace_session(&spec).unwrap().unwrap();
    assert_eq!(
        reopened.tabs, s3.tabs,
        "exit snapshot must never be overwritten by older worker"
    );
}

#[test]
fn failed_commit_does_not_mark_snapshot_saved_so_unchanged_retry_succeeds() {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(dir.path()).unwrap().0;
    let root = dir.path().join("ws-retry");
    std::fs::create_dir_all(&root).unwrap();
    let spec = WorkspaceSpec::SingleFolder(root.clone());
    let slot = slot_for(
        dir.path(),
        &spec,
        &Session::default(),
        &FolderTerminals::default(),
    );

    let target = sample_session("must_retry.rs");
    let payload = SavePayload {
        spec: spec.clone(),
        root,
        session: Some(target.clone()),
        terms: None,
    };

    assert!(slot.enqueue(payload.clone()));
    let fail_once = AtomicBool::new(true);
    let res = slot.drain_with(|job, ws, wt| {
        if fail_once.swap(false, Ordering::SeqCst) {
            anyhow::bail!("simulated transient redb commit error");
        }
        persist_to_store(&slot, &store, job, ws, wt)
    });
    assert!(res.is_err());
    assert!(store.workspace_session(&spec).unwrap().is_none());

    assert!(slot.enqueue(payload));
    slot.drain_with(|job, ws, wt| persist_to_store(&slot, &store, job, ws, wt))
        .unwrap();
    let saved = store.workspace_session(&spec).unwrap().unwrap();
    assert_eq!(saved.tabs, target.tabs);
}

#[test]
fn slots_table_evicts_idle_workspaces_while_pinning_in_flight_writers() {
    let dir = tempfile::TempDir::new().unwrap();
    let pinned_root = dir.path().join("pinned-ws");
    let pinned_spec = WorkspaceSpec::SingleFolder(pinned_root.clone());
    let pinned_slot = slot_for(
        dir.path(),
        &pinned_spec,
        &Session::default(),
        &FolderTerminals::default(),
    );
    assert!(pinned_slot.enqueue(SavePayload {
        spec: pinned_spec.clone(),
        root: pinned_root,
        session: Some(sample_session("busy.rs")),
        terms: None,
    }));

    for idx in 0..96 {
        let spec = WorkspaceSpec::SingleFolder(dir.path().join(format!("idle-{idx}")));
        let _ = slot_for(
            dir.path(),
            &spec,
            &Session::default(),
            &FolderTerminals::default(),
        );
    }

    let entries = SLOTS.get().unwrap().lock().unwrap();
    assert!(
        entries.len() <= MAX_WORKSPACE_SLOTS,
        "expected <= {MAX_WORKSPACE_SLOTS} slots, got {}",
        entries.len()
    );
    assert!(
        entries.iter().any(|(k, _)| k.spec == pinned_spec),
        "in-flight workspace slot must never be evicted"
    );
    drop(entries);
    let _ = pinned_slot.drain_with(|_, _, _| Ok(()));
}
