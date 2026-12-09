use super::*;

#[test]
fn hybrid_memory_ranks_semantic_subwords_verifies_live_citations_and_blocks_secrets() {
    let scratch =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-memory-tests");
    fs::create_dir_all(&scratch).unwrap();
    let home = tempfile::tempdir_in(&scratch).unwrap();
    let ws = tempfile::tempdir_in(&scratch).unwrap();
    fs::create_dir_all(ws.path().join("src")).unwrap();
    fs::write(
        ws.path().join("src/api.rs"),
        "pub const VERSION: &str = \"v2\";\nfn sync() {}\n",
    )
    .unwrap();
    fs::write(ws.path().join("docs.md"), "Line 1\nLine 2\n").unwrap();

    let store = RepoMemoryStore::open(home.path(), ws.path()).unwrap();

    // 1. Secret guard blocks leaked API keys and bound credentials.
    assert!(
        store
            .upsert(&UpsertInput {
                id: "bad-key",
                kind: MemoryKind::Pitfall,
                topic: "Auth",
                fact: "Never hardcode sk-proj-123456 in tests",
                citations: &[],
                secret: None,
            })
            .is_err()
    );
    assert!(
        store
            .upsert(&UpsertInput {
                id: "bound-secret",
                kind: MemoryKind::Pitfall,
                topic: "Auth",
                fact: "Uses MY_BOUND_TOKEN",
                citations: &[],
                secret: Some("MY_BOUND_TOKEN"),
            })
            .is_err()
    );

    // 2. Store two distinct chunks with citations.
    let saved = store
        .upsert(&UpsertInput {
            id: "api-version-sync",
            kind: MemoryKind::Invariant,
            topic: "API version synchronization",
            fact: "Whenever VERSION changes in src/api.rs, update docs.md in the same edit.",
            citations: &["src/api.rs:1".into(), "docs.md:2".into()],
            secret: Some("MY_BOUND_TOKEN"),
        })
        .unwrap();
    assert_eq!(saved["chunk"]["citationStatus"], "verified");

    store
        .upsert(&UpsertInput {
            id: "cache-ttl-monotonic",
            kind: MemoryKind::Architecture,
            topic: "Anthropic prompt cache TTL ordering",
            fact: "Prefix breakpoints must have TTL >= rolling tail TTL (1h before 5m).",
            citations: &[],
            secret: None,
        })
        .unwrap();

    // 3. Hybrid BM25 + 256-dim subword vector matches morphological variants ("synchronizing versions").
    let hits = store
        .search(&SearchInput {
            query: "synchronizing api versions",
            kind: None,
            path: Some("src/api.rs"),
            limit: 5,
        })
        .unwrap();
    let chunks = hits["chunks"].as_array().unwrap();
    assert_eq!(chunks[0]["id"], "api-version-sync");
    assert_eq!(chunks[0]["citationStatus"], "verified");

    // 4. Deleting `docs.md` flips `citationStatus` to `"stale"` automatically at read time!
    fs::remove_file(ws.path().join("docs.md")).unwrap();
    let after_del = store
        .search(&SearchInput {
            query: "VERSION sync",
            kind: Some(MemoryKind::Invariant),
            path: None,
            limit: 5,
        })
        .unwrap();
    assert_eq!(after_del["chunks"][0]["citationStatus"], "stale");
    assert_eq!(
        after_del["chunks"][0]["staleCitations"],
        json!(["docs.md:2"])
    );

    // 5. Self-healing update + delete.
    assert_eq!(
        store.delete("cache-ttl-monotonic").unwrap()["deleted"],
        true
    );
    assert_eq!(store.list(None, 0, 10).unwrap()["total"], 1);
}
