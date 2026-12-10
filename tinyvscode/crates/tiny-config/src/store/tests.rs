use std::path::Path;

use redb::ReadableDatabase as _;

use super::{
    FolderTerminals, Grant, MAX_TERMINAL_SNAPSHOTS, PLUGIN_STORAGE_BYTES, PluginScope,
    SavedTerminal, Session, SessionTab, Store, TERMINAL_SNAPSHOT_BYTES,
};

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::TempDir::new().unwrap();
    let (s, notice) = Store::open(dir.path()).unwrap();
    assert_eq!(notice, None);
    (dir, s)
}

#[test]
fn trusting_a_folder_covers_what_is_inside_it() {
    let (_dir, s) = store();
    let code = Path::new("/home/me/code");
    assert!(!s.is_trusted(&code.join("repo")).unwrap());
    s.trust(code).unwrap();
    assert!(s.is_trusted(code).unwrap());
    assert!(s.is_trusted(&code.join("repo/sub")).unwrap());
    assert!(!s.is_trusted(Path::new("/home/me")).unwrap());
    assert!(!s.is_trusted(Path::new("/home/me/code-other")).unwrap());
}

#[test]
fn sessions_survive_reopening_the_store() {
    let dir = tempfile::TempDir::new().unwrap();
    let folder = Path::new("/work/repo");
    let session = Session {
        editors: std::collections::BTreeMap::default(),
        cli_chats: Vec::new(),
        active_cli: 0,
        split_tab: None,
        split_ratio: 0.0,
        focused_pane: 0,
        tabs: vec![
            SessionTab::Editor("src/lib.rs".into()),
            SessionTab::Diff {
                path: "a b.txt".into(),
                staged: true,
            },
        ],
        active_tab: 1,
        terminals: vec!["zsh 1".into(), "test".into()],
        show_terminal: true,
        show_sidebar: false,
        split: true,
        side_view: "files".into(),
        side_width: Some(280.0),
        terminal_height: None,
    };
    {
        let (s, _) = Store::open(dir.path()).unwrap();
        assert_eq!(s.session(folder).unwrap(), None);
        s.save_session(folder, &session).unwrap();
        s.save_session(Path::new("/work/other"), &Session::default())
            .unwrap();
    }
    let (s, notice) = Store::open(dir.path()).unwrap();
    assert_eq!(notice, None);
    assert_eq!(s.session(folder).unwrap(), Some(session));
}

#[test]
fn two_windows_share_one_store() {
    let dir = tempfile::TempDir::new().unwrap();
    let (first, _) = Store::open(dir.path()).unwrap();
    first.trust(Path::new("/work")).unwrap();

    let (second, notice) = Store::open(dir.path()).unwrap();
    assert_eq!(notice, None);
    assert!(!dir.path().join("state.redb.bad").exists());
    assert!(second.is_trusted(Path::new("/work/repo")).unwrap());

    second.set_choice("theme", Some("Nord")).unwrap();
    assert_eq!(first.choice("theme").unwrap().as_deref(), Some("Nord"));
}

#[test]
fn a_damaged_store_is_set_aside() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(dir.path().join("state.redb"), b"first damaged bytes").unwrap();
    let (s, notice) = Store::open(dir.path()).unwrap();
    assert!(notice.unwrap().contains("state.redb.bad"));
    s.trust(Path::new("/x")).unwrap();
    drop(s);

    std::fs::write(dir.path().join("state.redb"), b"second damaged bytes").unwrap();
    let (_s, notice) = Store::open(dir.path()).unwrap();
    assert!(notice.unwrap().contains("state.redb.bad.1"));
}

#[cfg(unix)]
#[test]
fn transient_io_error_does_not_wipe_the_store() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::TempDir::new().unwrap();
    let db_path = dir.path().join("state.redb");
    {
        let (s, _) = Store::open(dir.path()).unwrap();
        s.trust(Path::new("/important/repo")).unwrap();
    }
    std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o400)).unwrap();
    if std::fs::OpenOptions::new()
        .write(true)
        .open(&db_path)
        .is_err()
    {
        assert!(Store::open(dir.path()).is_err());
        assert!(!dir.path().join("state.redb.bad").exists());
    }
    std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let (reopened, notice) = Store::open(dir.path()).unwrap();
    assert_eq!(notice, None);
    assert!(reopened.is_trusted(Path::new("/important/repo")).unwrap());
}

#[test]
fn choices_and_never_keys_and_server_picks() {
    let (dir, s) = store();
    s.set_choice("theme", Some("Dracula")).unwrap();
    assert_eq!(s.choice("theme").unwrap().as_deref(), Some("Dracula"));
    s.set_choice("theme", None).unwrap();
    assert_eq!(s.choice("theme").unwrap(), None);

    s.set_never("lsp.never.py").unwrap();
    assert!(s.never("lsp.never.py"));
    s.set_server_choice("py", "basedpyright-langserver --stdio")
        .unwrap();
    assert_eq!(
        s.server_choice("py").as_deref(),
        Some("basedpyright-langserver --stdio")
    );
    drop(s);
    let (reopened, _) = Store::open(dir.path()).unwrap();
    assert!(reopened.never("lsp.never.py"));
    assert!(reopened.server_choice("py").is_some());
}

#[test]
fn plugin_storage_is_separate_per_plugin_and_capped() {
    let (_dir, s) = store();
    s.plugin_set("a", "k", b"one").unwrap();
    s.plugin_set("ab", "k", b"two").unwrap();
    assert_eq!(
        s.plugin_get("a", "k").unwrap().as_deref(),
        Some(&b"one"[..])
    );
    assert_eq!(
        s.plugin_get("ab", "k").unwrap().as_deref(),
        Some(&b"two"[..])
    );

    let big = vec![0u8; PLUGIN_STORAGE_BYTES];
    assert!(s.plugin_set("a", "big", &big).is_err());
    let most = vec![0u8; PLUGIN_STORAGE_BYTES - 64];
    s.plugin_set("a", "k", &most).unwrap();
    s.plugin_set("a", "k", &most).unwrap();
    s.plugin_set("ab", "k2", b"fine").unwrap();
}

#[test]
fn plugin_grants_escalation_and_signer_continuity() {
    let (_dir, s) = store();
    assert_eq!(s.plugin_grant("gh-issues").unwrap(), None);

    let grant = Grant {
        enabled: true,
        permissions: vec!["read:workspace".into(), "net:http".into()],
        host_permissions: vec!["https://api.github.com/*".into()],
        signer_pubkey: Some("pk_one=".into()),
        manifest_sha256: "abc".into(),
    };
    s.set_plugin_grant("gh-issues", &grant).unwrap();
    assert_eq!(s.plugin_grant("gh-issues").unwrap(), Some(grant.clone()));
    assert_eq!(s.plugin_grants().unwrap().len(), 1);

    // Same permissions + same signer -> no approval needed
    assert!(!grant.needs_approval(&grant.permissions, &grant.host_permissions, Some("pk_one=")));
    // New permission -> escalation
    assert!(grant.needs_approval(
        &["read:workspace".into(), "write:editor".into()],
        &grant.host_permissions,
        Some("pk_one=")
    ));
    // New host -> escalation
    assert!(grant.needs_approval(
        &grant.permissions,
        &["https://evil.org/*".into()],
        Some("pk_one=")
    ));
    // Key rotation or downgrade to unsigned -> escalation
    assert!(grant.needs_approval(&grant.permissions, &grant.host_permissions, Some("pk_two=")));
    assert!(grant.needs_approval(&grant.permissions, &grant.host_permissions, None));

    s.remove_plugin_grant("gh-issues").unwrap();
    assert_eq!(s.plugin_grant("gh-issues").unwrap(), None);
}

#[test]
fn scoped_plugin_kv_global_workspace_and_purge() {
    let (_dir, s) = store();
    let ws1 = Path::new("/work/alpha");
    let ws2 = Path::new("/work/beta");

    s.plugin_set_scoped("todo", PluginScope::Global, "theme", b"dark")
        .unwrap();
    s.plugin_set_scoped("todo", PluginScope::Workspace(ws1), "items", b"[1]")
        .unwrap();
    s.plugin_set_scoped("todo", PluginScope::Workspace(ws2), "items", b"[2]")
        .unwrap();

    assert_eq!(
        s.plugin_get_scoped("todo", PluginScope::Workspace(ws1), "items")
            .unwrap()
            .as_deref(),
        Some(&b"[1]"[..])
    );
    assert_eq!(
        s.plugin_get_scoped("todo", PluginScope::Workspace(ws2), "items")
            .unwrap()
            .as_deref(),
        Some(&b"[2]"[..])
    );
    assert_eq!(
        s.plugin_list_scoped("todo", PluginScope::Workspace(ws1), "")
            .unwrap(),
        ["items"]
    );
    assert!(
        s.plugin_delete_scoped("todo", PluginScope::Workspace(ws2), "items")
            .unwrap()
    );
    assert_eq!(s.plugin_clear_all("todo").unwrap(), 2);
    assert_eq!(
        s.plugin_get_scoped("todo", PluginScope::Global, "theme")
            .unwrap(),
        None
    );
}

#[test]
fn folder_keys_snapshots_and_compaction() {
    let (dir, mut first) = store();
    let real = dir.path().join("workspace");
    std::fs::create_dir_all(&real).unwrap();
    first.trust(&real.join(".")).unwrap();
    assert!(first.is_trusted(&real).unwrap());

    let meta = FolderTerminals {
        tabs: vec![SavedTerminal {
            id: 42,
            group_id: 1,
            custom_title: Some("server".into()),
            title: "cargo run".into(),
            cwd: Some(real.clone()),
        }],
        active: 0,
    };
    first.save_folder_terminals(&real, &meta).unwrap();
    assert_eq!(first.folder_terminals(&real).unwrap(), Some(meta));
    assert!(
        first
            .save_terminal_snapshot(1, &vec![b'x'; TERMINAL_SNAPSHOT_BYTES + 1])
            .is_err()
    );

    let max_snaps = u64::try_from(MAX_TERMINAL_SNAPSHOTS).unwrap();
    for id in 1..=(max_snaps + 2) {
        first
            .save_terminal_snapshot(id, format!("snap-{id}").as_bytes())
            .unwrap();
    }
    assert_eq!(first.terminal_snapshot(1).unwrap(), None);
    assert!(first.terminal_snapshot(max_snaps + 2).unwrap().is_some());
    first.remove_terminal_snapshot(max_snaps + 2).unwrap();

    let (second, _) = Store::open(dir.path()).unwrap();
    let active_read = second.db.begin_read().unwrap();
    assert!(!first.compact().unwrap());
    drop(active_read);
    drop(second);
    let _ = first.compact().unwrap();
}

#[test]
fn recent_entries_pin_mru_clear_and_workspace_session_compat() {
    let (_dir, s) = store();
    let alpha = crate::WorkspaceSpec::SingleFolder("/work/alpha".into());
    let beta = crate::WorkspaceSpec::SingleFolder("/work/beta".into());
    let multi = alpha.with_added_folder(Path::new("/work/gamma")).unwrap();

    s.record_recent(&crate::WorkspaceSpec::NoWorkspace).unwrap();
    assert!(s.recent_entries().unwrap().is_empty());

    s.record_recent(&alpha).unwrap();
    s.record_recent(&beta).unwrap();
    s.record_recent(&multi).unwrap();
    assert_eq!(s.recent_entries().unwrap().len(), 3);
    assert_eq!(s.recent_entries().unwrap()[0].spec, multi);

    // Pin alpha -> moves above newer unpinned entries and survives clear_unpinned_recent
    assert!(s.set_recent_pinned(&alpha.storage_key(), true).unwrap());
    let ordered = s.recent_entries().unwrap();
    assert_eq!(ordered[0].spec, alpha);
    assert!(ordered[0].pinned);

    assert_eq!(s.clear_unpinned_recent().unwrap(), 2);
    let after_clear = s.recent_entries().unwrap();
    assert_eq!(after_clear.len(), 1);
    assert_eq!(after_clear[0].spec, alpha);

    // SingleFolder workspace_session shares storage key with Store::session
    let sess = Session {
        active_tab: 2,
        ..Session::default()
    };
    s.save_workspace_session(&alpha, &sess).unwrap();
    assert_eq!(s.session(Path::new("/work/alpha")).unwrap(), Some(sess));

    assert!(s.remove_recent(&alpha.storage_key()).unwrap());
    assert!(s.recent_entries().unwrap().is_empty());
}

#[test]
fn terminal_snapshots_compress_in_store_and_preserve_legacy_records() {
    use redb::ReadableTable as _;

    let (_dir, s) = store();
    // Legacy uncompressed format (`8`-byte BE seq + raw bytes, no `snap_seq:` row) still reads cleanly.
    let legacy_raw = b"legacy terminal line\r\n";
    {
        let write = s.db.begin_write().unwrap();
        {
            let mut tbl = write.open_table(super::TERMINAL_STATE).unwrap();
            let mut legacy = Vec::new();
            legacy.extend_from_slice(&7u64.to_be_bytes());
            legacy.extend_from_slice(legacy_raw);
            tbl.insert("snap:77", legacy.as_slice()).unwrap();
        }
        write.commit().unwrap();
    }
    assert_eq!(
        s.terminal_snapshot(77).unwrap().as_deref(),
        Some(&legacy_raw[..])
    );

    // Repetitive 128 KiB ANSI scrollback must store compressed (< 16 KiB) in `snap:<id>` plus `snap_seq:<id>`.
    let mut ansi = Vec::with_capacity(128 << 10);
    while ansi.len() < (128 << 10) {
        ansi.extend_from_slice(
            b"\x1b[38;2;120;180;240mCompiling tiny-app v0.1.0 (/ws/crates/tiny-app)\x1b[0m\r\n",
        );
    }
    ansi.truncate(128 << 10);
    s.save_terminal_snapshot(88, &ansi).unwrap();
    assert_eq!(s.terminal_snapshot(88).unwrap().as_deref(), Some(&ansi[..]));

    {
        let read = s.db.begin_read().unwrap();
        let tbl = read.open_table(super::TERMINAL_STATE).unwrap();
        let stored_len = tbl.get("snap:88").unwrap().unwrap().value().len();
        assert!(
            stored_len < (16 << 10),
            "expected gzipped terminal snapshot < 16 KiB, got {stored_len} bytes"
        );
        assert!(
            tbl.get("snap_seq:88").unwrap().is_some(),
            "expected compact seq index entry snap_seq:88"
        );
    }

    s.remove_terminal_snapshot(88).unwrap();
    assert_eq!(s.terminal_snapshot(88).unwrap(), None);
    let read = s.db.begin_read().unwrap();
    let tbl = read.open_table(super::TERMINAL_STATE).unwrap();
    assert!(tbl.get("snap_seq:88").unwrap().is_none());
}
