use super::*;
use crate::{Store, WorkspaceSpec};
use redb::ReadableDatabase;
use std::path::Path;

fn fixture() -> tempfile::TempDir {
    let base =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/workspace-resume-tests");
    std::fs::create_dir_all(&base).unwrap();
    tempfile::TempDir::new_in(base).unwrap()
}
fn draft(text: &str) -> Session {
    Session {
        editors: [(
            "note.txt".into(),
            EditorCheckpoint {
                draft: Some(Arc::from(text)),
                cursor: Some(2),
                ..Default::default()
            },
        )]
        .into(),
        ..Default::default()
    }
}
#[test]
fn checkpoint_reopens_drafts_rejects_stale_writer_and_collects_discarded_text() {
    let home = fixture();
    let spec = WorkspaceSpec::SingleFolder(home.path().join("workspace"));
    let first = draft("first");
    let second = draft("second");
    {
        let (store, _) = Store::open(home.path()).unwrap();
        store
            .save_workspace_state(&spec, Some(&first), None)
            .unwrap();
    }
    let (store, _) = Store::open(home.path()).unwrap();
    assert_eq!(store.workspace_session(&spec).unwrap(), Some(first.clone()));
    store
        .compare_workspace_state(&spec, Some(&first), None, Some(&second), None)
        .unwrap();
    assert!(
        store
            .compare_workspace_state(&spec, Some(&first), None, Some(&draft("stale")), None)
            .is_err()
    );
    assert_eq!(
        store.workspace_session(&spec).unwrap(),
        Some(second.clone())
    );
    store
        .compare_workspace_state(&spec, Some(&second), None, Some(&Session::default()), None)
        .unwrap();
    let read = store.db.begin_read().unwrap();
    let table = read.open_table(SESSION).unwrap();
    assert!(
        !table
            .iter()
            .unwrap()
            .any(|row| row.unwrap().0.value().starts_with("draft:"))
    );
}

#[test]
fn terminal_ids_never_repeat_after_reopening_the_database() {
    let home = fixture();
    let first = {
        let (store, _) = Store::open(home.path()).unwrap();
        store.allocate_terminal_id(5).unwrap()
    };
    let (store, _) = Store::open(home.path()).unwrap();
    assert!(store.allocate_terminal_id(0).unwrap() > first);
}

#[test]
fn checkpoint_survives_forced_process_termination() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let home = fixture();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "store::checkpoint::tests::checkpoint_child",
            "--nocapture",
        ])
        .env("TINY_CHECKPOINT_CHILD", home.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let ready = output
            .lines()
            .any(|line| line.is_ok_and(|line| line.contains("CHECKPOINT_COMMITTED")));
        let _ = tx.send(ready);
    });
    let ready = rx.recv_timeout(std::time::Duration::from_secs(30));
    let _ = child.kill();
    child.wait().unwrap();
    reader.join().unwrap();
    assert_eq!(
        ready,
        Ok(true),
        "child must acknowledge a committed checkpoint"
    );
    let (store, _) = Store::open(home.path()).unwrap();
    let spec = WorkspaceSpec::SingleFolder(home.path().join("workspace"));
    assert_eq!(
        store.workspace_session(&spec).unwrap(),
        Some(draft("durable"))
    );
}

#[test]
fn checkpoint_child() {
    use std::io::Write;
    let Some(home) = std::env::var_os("TINY_CHECKPOINT_CHILD") else {
        return;
    };
    let home = std::path::PathBuf::from(home);
    let (store, _) = Store::open(&home).unwrap();
    store
        .save_workspace_state(
            &WorkspaceSpec::SingleFolder(home.join("workspace")),
            Some(&draft("durable")),
            None,
        )
        .unwrap();
    println!("CHECKPOINT_COMMITTED");
    std::io::stdout().flush().unwrap();
    let mut input = String::new();
    // The parent keeps stdin open and kills the child after the durable acknowledgement.
    let _ = std::io::stdin().read_line(&mut input);
}

#[test]
fn corrupt_draft_is_reported_without_replacing_the_manifest() {
    let home = fixture();
    let spec = WorkspaceSpec::SingleFolder(home.path().join("workspace"));
    let (store, _) = Store::open(home.path()).unwrap();
    store
        .save_workspace_state(&spec, Some(&draft("recover me")), None)
        .unwrap();
    let key = format!("draft:{}", hex::encode(Sha256::digest(b"recover me")));
    let write = store.db.begin_write().unwrap();
    {
        let mut table = write.open_table(SESSION).unwrap();
        table.insert(key.as_str(), b"corrupt".as_slice()).unwrap();
    }
    write.commit().unwrap();
    assert!(
        store
            .workspace_session(&spec)
            .unwrap_err()
            .to_string()
            .contains("checksum")
    );
    assert!(
        store
            .compare_workspace_state(
                &spec,
                Some(&Session::default()),
                None,
                Some(&Session::default()),
                None
            )
            .is_err()
    );
    let read = store.db.begin_read().unwrap();
    assert!(
        read.open_table(SESSION)
            .unwrap()
            .get(key.as_str())
            .unwrap()
            .is_some()
    );
}
