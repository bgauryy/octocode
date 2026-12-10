use super::*;
use tiny_core::config::{SavedTerminal, SessionTab};

fn empty_slot() -> Arc<WorkspaceSlot> {
    Arc::new(WorkspaceSlot {
        state: Mutex::new(SlotState {
            seeded: true,
            committed_session: Session::default(),
            committed_terms: FolderTerminals::default(),
            in_flight: false,
            in_flight_target: None,
            pending: None,
        }),
        idle: Condvar::new(),
    })
}
fn session(name: &str) -> Session {
    Session {
        tabs: vec![SessionTab::Editor(name.into())],
        ..Session::default()
    }
}
fn terms(ids: &[u64]) -> FolderTerminals {
    FolderTerminals {
        tabs: ids
            .iter()
            .map(|id| SavedTerminal {
                id: *id,
                ..SavedTerminal::default()
            })
            .collect(),
        active: 0,
    }
}
fn fixture() -> (tempfile::TempDir, Store, WorkspaceSpec, PathBuf) {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/tiny-architecture/writer-tests");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let store = Store::open(dir.path()).unwrap().0;
    let root = dir.path().join("workspace");
    let spec = WorkspaceSpec::SingleFolder(root.clone());
    (dir, store, spec, root)
}

#[test]
fn terminal_only_saves_preserve_pending_and_persisted_editor_state() {
    let (_dir, store, spec, root) = fixture();
    let slot = empty_slot();
    let editor = session("unsaved-navigation.rs");
    assert!(slot.enqueue(SavePayload {
        spec: spec.clone(),
        root: root.clone(),
        session: Some(editor.clone()),
        terms: Some(terms(&[1, 2]))
    }));
    assert!(!slot.enqueue(SavePayload {
        spec: spec.clone(),
        root: root.clone(),
        session: None,
        terms: Some(terms(&[1]))
    }));
    slot.drain_with(|job, ws, wt| persist_to_store(&slot, &store, job, ws, wt))
        .unwrap();
    assert_eq!(store.workspace_session(&spec).unwrap().unwrap(), editor);
    assert_eq!(store.folder_terminals(&root).unwrap().unwrap(), terms(&[1]));
    slot.flush_sync_with(
        SavePayload {
            spec: spec.clone(),
            root: root.clone(),
            session: None,
            terms: Some(terms(&[])),
        },
        |job, ws, wt| persist_to_store(&slot, &store, job, ws, wt),
    )
    .unwrap();
    assert_eq!(store.workspace_session(&spec).unwrap().unwrap(), editor);
    assert_eq!(store.folder_terminals(&root).unwrap().unwrap(), terms(&[]));
}

#[test]
fn work_enqueued_during_a_synchronous_flush_is_not_stranded() {
    let (_dir, store, spec, root) = fixture();
    let slot = empty_slot();
    let newer = session("newer.rs");
    let mut queued = false;
    slot.flush_sync_with(
        SavePayload {
            spec: spec.clone(),
            root: root.clone(),
            session: Some(session("old.rs")),
            terms: Some(terms(&[1])),
        },
        |job, ws, wt| {
            if !queued {
                queued = true;
                assert!(!slot.enqueue(SavePayload {
                    spec: spec.clone(),
                    root: root.clone(),
                    session: Some(newer.clone()),
                    terms: None
                }));
            }
            persist_to_store(&slot, &store, job, ws, wt)
        },
    )
    .unwrap();
    assert_eq!(store.workspace_session(&spec).unwrap().unwrap(), newer);
    assert_eq!(store.folder_terminals(&root).unwrap().unwrap(), terms(&[1]));
    let state = slot.state.lock().unwrap();
    assert!(!state.in_flight && state.pending.is_none());
}

#[test]
fn held_idle_slot_is_not_evicted_while_a_caller_can_still_enqueue() {
    let held = empty_slot();
    let mut entries = vec![(
        SlotKey {
            home: "home".into(),
            spec: WorkspaceSpec::SingleFolder("held".into()),
        },
        Arc::clone(&held),
    )];
    for index in 1..MAX_WORKSPACE_SLOTS {
        entries.push((
            SlotKey {
                home: "home".into(),
                spec: WorkspaceSpec::SingleFolder(index.to_string().into()),
            },
            empty_slot(),
        ));
    }
    prune_idle_slots(&mut entries);
    assert!(
        entries.iter().any(|(_, slot)| Arc::ptr_eq(slot, &held)),
        "evicting a held slot permits two independent writers for one workspace"
    );
    assert!(entries.len() < MAX_WORKSPACE_SLOTS);
}

#[test]
fn parked_terminal_update_follows_an_in_flight_active_snapshot() {
    let (_dir, store, spec, root) = fixture();
    let store = Arc::new(store);
    let slot = empty_slot();
    let editor = session("active.rs");
    assert!(slot.enqueue(SavePayload {
        spec: spec.clone(),
        root: root.clone(),
        session: Some(editor.clone()),
        terms: Some(terms(&[1, 2])),
    }));
    let entered = Arc::new(std::sync::Barrier::new(2));
    let release = Arc::new(std::sync::Barrier::new(2));
    let worker_slot = Arc::clone(&slot);
    let worker_store = Arc::clone(&store);
    let worker_entered = Arc::clone(&entered);
    let worker_release = Arc::clone(&release);
    let worker = std::thread::spawn(move || {
        let mut first = true;
        worker_slot
            .drain_with(|job, ws, wt| {
                if first {
                    first = false;
                    worker_entered.wait();
                    worker_release.wait();
                }
                persist_to_store(&worker_slot, &worker_store, job, ws, wt)
            })
            .unwrap();
    });
    entered.wait();
    assert!(!slot.enqueue(SavePayload {
        spec: spec.clone(),
        root: root.clone(),
        session: None,
        terms: Some(terms(&[1])),
    }));
    release.wait();
    worker.join().unwrap();
    assert_eq!(store.workspace_session(&spec).unwrap().unwrap(), editor);
    assert_eq!(store.folder_terminals(&root).unwrap().unwrap(), terms(&[1]));
}
