//! V5 regression tests: `SyncRollbackGuard` pre-enqueue rollback,
//! `document_set_mode` exclusive/shared lock coordination, and 16-slot
//! `CheckedCalls` ring buffer.

use super::*;
use crate::client::open_documents::{OpenDocuments, content_digest};
use crate::client::tests::document_sync::{client_with_fake_server_using, read_client_frame};

#[test]
fn open_documents_reserve_rollback_and_commit_stamp() {
    let mut docs = OpenDocuments::new(4);
    let uri = "file:///repo/a.ts";

    // Reserve version 1 for a fresh document, then simulate pre-enqueue drop rollback.
    let (v1, prev) = docs.reserve_version(uri);
    assert_eq!(v1, 1);
    assert!(prev.is_none());
    docs.rollback_with_synced(uri, v1, prev);
    assert_eq!(docs.version(uri), None);

    // Reserve and commit v1 with an initial SourceStamp.
    let (v1, _) = docs.reserve_version(uri);
    let d1 = content_digest("v1");
    let stamp = octocode_engine::stamp::SourceStamp {
        size: 10,
        modified_ns: 123,
        changed_ns: 123,
        inode: 7,
    };
    let evicted = docs.commit_record(uri, v1, "/repo/a.ts", d1, Some(stamp));
    assert!(evicted.is_none());
    assert_eq!(docs.version(uri), Some(1));
    assert_eq!(docs.unchanged(uri, d1), Some(1));

    // Reserve version 2 (change), then simulate pre-enqueue rollback -> restores v1 + digest!
    let (v2, prev2) = docs.reserve_version(uri);
    assert_eq!(v2, 2);
    assert!(prev2.is_some());
    docs.rollback_with_synced(uri, v2, prev2);
    assert_eq!(docs.version(uri), Some(1));
    assert_eq!(
        docs.unchanged(uri, d1),
        Some(1),
        "pre-enqueue rollback restores prior synced digest and stamp"
    );
}

#[tokio::test]
async fn document_set_mode_blocks_exclusive_close_until_shared_borrows_drop() {
    let (client, mut server, _server_w) =
        client_with_fake_server_using(NativeLspClient::new(ts_config()), 64 * 1024).await;
    let shared = client.shared_document_set().await;
    client
        .open_document("/tmp/a.ts".to_owned(), "const a = 1;\n")
        .await
        .expect("didOpen");
    let open_frame = read_client_frame(&mut server).await;
    assert_eq!(open_frame["method"], "textDocument/didOpen");

    // Start an exclusive close_all_documents in the background: it must wait
    // until `shared` drops!
    let closing = {
        let client = client.clone();
        tokio::spawn(async move {
            let exclusive = client.exclusive_document_set().await;
            client.close_all_documents_exclusive(&exclusive).await
        })
    };
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert!(
        !closing.is_finished(),
        "exclusive document set must block while a sibling shared guard is held"
    );

    // Drop the shared guard; now the exclusive close proceeds and sends didClose.
    drop(shared);
    closing
        .await
        .expect("join")
        .expect("close_all_documents_exclusive ok");
    let close_frame = read_client_frame(&mut server).await;
    assert_eq!(close_frame["method"], "textDocument/didClose");
}

#[test]
fn checked_calls_ring_buffer_tracks_16_concurrent_ids_without_eviction() {
    let checked = CheckedCalls::new();
    for id in 1..=16_u64 {
        assert!(!checked.contains(id));
        checked.record(id);
    }
    for id in 1..=16_u64 {
        assert!(
            checked.contains(id),
            "call id {id} must stay tracked in 16-slot ring"
        );
    }
    // 17th entry wraps slot 0 (id 1) while keeping 2..=16.
    checked.record(17);
    assert!(!checked.contains(1));
    assert!(checked.contains(17));
    for id in 2..=16_u64 {
        assert!(checked.contains(id));
    }
}
