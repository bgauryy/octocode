use super::{LOCK_CACHE, LOCK_CACHE_POLICY, Read, read};
use octocode_engine::stamp::settle_written_so_far;
use std::fs;

#[test]
fn lock_cache_memoizes_settled_lock_and_invalidates_on_edit_and_chmod() {
    let dir = tempfile::tempdir().expect("tempdir");
    let workspace = dir.path().join("ws");
    fs::create_dir_all(&workspace).expect("mkdir ws");
    let lock_path = dir.path().join(format!("{}.json", std::process::id()));
    let body = serde_json::json!({
        "version": 1,
        "pid": std::process::id(),
        "ide": "Visual Studio Code",
        "port": 43123,
        "token": "secret-token-a",
        "workspaceFolders": [workspace],
    });
    fs::write(&lock_path, body.to_string()).expect("write lock");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600)).expect("chmod 0600");
    }

    settle_written_so_far();

    let key = lock_path.to_string_lossy().into_owned();
    assert!(
        LOCK_CACHE.get(&key, LOCK_CACHE_POLICY, |_| ()).is_none(),
        "entry should start uncached"
    );
    match read(&lock_path) {
        Read::Lock {
            lock,
            canonical_folders,
        } => {
            assert_eq!(lock.port, 43123);
            assert!(lock.refusal.is_none());
            assert_eq!(canonical_folders.len(), 1);
        }
        _ => panic!("expected parsed lock"),
    }
    assert!(
        LOCK_CACHE.get(&key, LOCK_CACHE_POLICY, |_| ()).is_some(),
        "settled lock must be memoized in LOCK_CACHE"
    );

    // Changing permissions on unix to group-readable must invalidate the cache
    // entry immediately via the `mode` component of `LockMetaKey`.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o644)).expect("chmod 0644");
        settle_written_so_far();
        match read(&lock_path) {
            Read::Lock { lock, .. } => {
                assert!(
                    lock.refusal.is_some(),
                    "world/group-readable lock must be refused after chmod"
                );
                assert!(lock.token.is_empty(), "refused lock must clear token");
            }
            _ => panic!("expected refused lock after chmod"),
        }
        fs::set_permissions(&lock_path, fs::Permissions::from_mode(0o600)).expect("chmod 0600");
    }

    // Editing the lock with a newer port must invalidate the cached entry.
    let body_b = serde_json::json!({
        "version": 1,
        "pid": std::process::id(),
        "ide": "Visual Studio Code",
        "port": 43999,
        "token": "secret-token-b",
        "workspaceFolders": [dir.path().join("ws")],
    });
    fs::write(&lock_path, body_b.to_string()).expect("rewrite lock");
    settle_written_so_far();
    match read(&lock_path) {
        Read::Lock { lock, .. } => {
            assert_eq!(lock.port, 43999);
            assert!(lock.refusal.is_none());
        }
        _ => panic!("expected updated lock"),
    }

    // Repointing a symlinked workspace folder must be reflected immediately on
    // a LOCK_CACHE hit without re-writing the lock file.
    #[cfg(unix)]
    {
        let ws_a = dir.path().join("ws_a");
        let ws_b = dir.path().join("ws_b");
        let link = dir.path().join("ws_link");
        fs::create_dir_all(&ws_a).expect("mkdir ws_a");
        fs::create_dir_all(&ws_b).expect("mkdir ws_b");
        std::os::unix::fs::symlink(&ws_a, &link).expect("symlink a");
        let sym_lock = dir.path().join(format!("{}_sym.json", std::process::id()));
        let sym_body = serde_json::json!({
            "version": 1,
            "pid": std::process::id(),
            "ide": "Visual Studio Code",
            "port": 44001,
            "token": "secret-token-sym",
            "workspaceFolders": [link],
        });
        fs::write(&sym_lock, sym_body.to_string()).expect("write sym lock");
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&sym_lock, fs::Permissions::from_mode(0o600)).expect("chmod 0600");
        settle_written_so_far();

        match read(&sym_lock) {
            Read::Lock {
                canonical_folders, ..
            } => {
                assert_eq!(canonical_folders, vec![fs::canonicalize(&ws_a).expect("a")]);
            }
            _ => panic!("expected sym lock a"),
        }

        fs::remove_file(&link).expect("unlink");
        std::os::unix::fs::symlink(&ws_b, &link).expect("symlink b");
        match read(&sym_lock) {
            Read::Lock {
                canonical_folders, ..
            } => {
                assert_eq!(canonical_folders, vec![fs::canonicalize(&ws_b).expect("b")]);
            }
            _ => panic!("expected sym lock b"),
        }
    }
}
