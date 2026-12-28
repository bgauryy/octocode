use super::*;
use crate::types::LspLanguageServerConfig;

fn client() -> NativeLspClient {
    NativeLspClient::new(LspLanguageServerConfig {
        command: "server".into(),
        args: None,
        workspace_root: "/w".into(),
        language_id: Some("go".into()),
        document_language_ids: Default::default(),
        initialization_options: None,
        env: None,
        max_memory_mb: None,
        source: Default::default(),
        light_load: false,
    })
}

#[test]
fn snapshots_name_each_change() {
    let first = BTreeMap::from([
        ("a.go".to_owned(), "1".to_owned()),
        ("b.go".to_owned(), "1".to_owned()),
    ]);
    let exact = |_: &str, before: &str, after: &str| before == after;
    let second = BTreeMap::from([
        ("a.go".to_owned(), "2".to_owned()),
        ("c.go".to_owned(), "1".to_owned()),
    ]);
    let mut changes = changed_files(&first, &second, &|_| true, exact);
    changes.sort();
    assert_eq!(
        changes,
        vec![
            ("a.go".to_owned(), CHANGED),
            ("b.go".to_owned(), DELETED),
            ("c.go".to_owned(), CREATED),
        ]
    );
    assert_eq!(
        changed_files(&second, &second, &|_| true, exact),
        Vec::new()
    );
    // Stamps the caller proves the same file owe no event.
    let restamped = BTreeMap::from([
        ("a.go".to_owned(), "2'".to_owned()),
        ("c.go".to_owned(), "1".to_owned()),
    ]);
    let same_a = |path: &str, before: &str, after: &str| {
        before == after || (path == "a.go" && after == "2'")
    };
    assert_eq!(
        changed_files(&second, &restamped, &|_| true, same_a),
        Vec::new()
    );
}

/// The snapshot is keyed by absolute path: a request rooted elsewhere in the
/// same tree compares the same files, and a file outside what its capture
/// walked is kept, never reported deleted.
#[test]
fn a_capture_from_another_root_reports_only_real_changes() {
    let tree = std::path::Path::new("/w");
    let sub = tree.join("sub");
    let exact = |_: &str, before: &str, after: &str| before == after;
    let first = WatchedFileUpdate::new(
        tree,
        &[tree.to_path_buf()],
        None,
        BTreeMap::from([
            ("sub/a.rs".to_owned(), "1".to_owned()),
            ("b.rs".to_owned(), "1".to_owned()),
        ]),
        exact,
    )
    .expect("first");
    let narrower = WatchedFileUpdate::new(
        &sub,
        std::slice::from_ref(&sub),
        first.current.as_ref(),
        BTreeMap::from([("a.rs".to_owned(), "1".to_owned())]),
        exact,
    )
    .expect("narrower");
    assert!(narrower.changes.is_empty(), "{:?}", narrower.changes);
    assert!(
        narrower
            .current
            .as_ref()
            .is_some_and(|current| current.contains_key("/w/b.rs")),
        "kept unjudged"
    );
    let deleted = WatchedFileUpdate::new(
        tree,
        &[tree.to_path_buf()],
        narrower.current.as_ref(),
        BTreeMap::from([("sub/a.rs".to_owned(), "1".to_owned())]),
        exact,
    )
    .expect("deleted");
    assert_eq!(deleted.changes.len(), 1, "{:?}", deleted.changes);
    assert_eq!(deleted.changes[0]["type"], DELETED);
}

#[tokio::test]
async fn failed_notifications_keep_the_previous_snapshot() {
    let client = client();
    let root = crate::test_support::TmpDir::new();
    let first = BTreeMap::from([("a.rs".to_owned(), "before".to_owned())]);
    let unchanged = |_: &str, before: &str, after: &str| before == after;
    *client.inner.watched_files.lock().expect("snapshot") =
        Some(std::sync::Arc::new(WatchedSnapshot::from(first.clone())));
    let next = BTreeMap::from([("a.rs".to_owned(), "after".to_owned())]);
    assert!(
        client
            .sync_watched_files(WatchSync::BeforeRead, |previous| async move {
                WatchedFileUpdate::new(
                    &root,
                    &[root.to_path_buf()],
                    previous.as_deref(),
                    next,
                    unchanged,
                )
            })
            .await
            .is_err()
    );
    assert_eq!(
        client
            .inner
            .watched_files
            .lock()
            .expect("snapshot")
            .as_deref()
            .map(|snapshot| &**snapshot),
        Some(&first),
        "a missing connection must not acknowledge the unsent change"
    );
}

/// A capture with the key of the one the snapshot came from (root, walked
/// directories, digest) found the same files: it owes no events and is not
/// compared or rebuilt, so the stored snapshot stays the same allocation.
/// The same digest under another root is compared as before.
#[test]
fn an_unchanged_capture_keeps_the_snapshot_without_comparing() {
    let root = std::path::Path::new("/w");
    let covered = [root.to_path_buf()];
    let files = BTreeMap::from([("a.rs".to_owned(), "1".to_owned())]);
    // Counts the content comparisons a capture asks for; none of these
    // captures has a stamp that differs from the snapshot's.
    let compared = std::cell::Cell::new(0);
    let never = |_: &str, before: &str, after: &str| {
        compared.set(compared.get() + 1);
        before == after
    };
    let first = WatchedFileUpdate::of_capture(root, &covered, None, &files, "d1", never)
        .expect("first")
        .current
        .expect("a first snapshot");
    let same = WatchedFileUpdate::of_capture(root, &covered, Some(&first), &files, "d1", never)
        .expect("same");
    assert!(same.current.is_none(), "the snapshot stands");
    assert!(same.changes.is_empty());
    let edited = BTreeMap::from([("a.rs".to_owned(), "2".to_owned())]);
    let changed = WatchedFileUpdate::of_capture(
        root,
        &covered,
        Some(&first),
        &edited,
        "d2",
        |_: &str, before: &str, after: &str| before == after,
    )
    .expect("changed");
    assert_eq!(changed.changes.len(), 1, "{:?}", changed.changes);
    assert_eq!(changed.changes[0]["type"], CHANGED);
    let elsewhere = std::path::Path::new("/x");
    let moved = WatchedFileUpdate::of_capture(
        elsewhere,
        &[elsewhere.to_path_buf()],
        Some(&first),
        &files,
        "d1",
        never,
    )
    .expect("elsewhere");
    assert_eq!(moved.changes.len(), 1, "{:?}", moved.changes);
    assert_eq!(moved.changes[0]["type"], CREATED);
    assert_eq!(compared.get(), 0, "no stamp differed");
}
