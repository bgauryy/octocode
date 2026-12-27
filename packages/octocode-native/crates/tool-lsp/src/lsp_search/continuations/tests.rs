use super::*;
use octocode_test_support::json_fixture;
use serde_json::json;

fn query() -> LspSearchQuery {
    serde_json::from_value(json_fixture(
        r#"{
            "operation": "references",
            "path": "/repo/a.ts",
            "symbolName": "target",
            "line": 1
        }"#,
    ))
    .expect("query")
}
fn soon() -> std::time::Instant {
    std::time::Instant::now() + std::time::Duration::from_secs(30)
}

fn selected(value: &str) -> ResponseScope {
    ResponseScope {
        generation: "source-revision".into(),
        answers: Some(Arc::new(Mutex::new(
            serde_json::from_value(json!({"provider-request":{"text":value,"rows":[1,2,3]}}))
                .expect("answers"),
        ))),
        ..Default::default()
    }
}
fn row() -> Value {
    let call = octocode_runtime_base::response::collection::continued_page(
        octocode_runtime_base::id::ToolId::LspSearch,
        lsp_search_query::to_row(&query()),
        "page",
        2,
        &[("snapshot", json!("lsp-v1:selected"))],
    )
    .expect("call")
    .build();
    json!({"status":"success","operation":"references","pagination":{"hasMore":true},"next":{"nextPage":call}})
}
fn next(row: &Value) -> LspSearchQuery {
    serde_json::from_value(row["next"]["nextPage"]["input"]["queries"][0].clone())
        .expect("issued query")
}
fn raw(scope: &ResponseScope) -> Value {
    serde_json::to_value(
        &*scope
            .answers
            .as_ref()
            .expect("answers")
            .lock()
            .expect("lock"),
    )
    .expect("raw")
}

#[test]
fn issued_pages_keep_the_original_answer_when_a_fresh_provider_answer_changes() {
    let dir = tempfile::tempdir().expect("directory");
    let store = ContinuationAnswers::new(
        CacheConfig::derived(),
        Some(dir.path().into()),
        "policy".into(),
    );
    let mut first = row();
    store
        .retain(
            &mut first,
            &selected("FIRST_PROVIDER_EVIDENCE"),
            None,
            soon(),
        )
        .expect("retain");
    let first_query = next(&first);
    let mut fresh = row();
    store
        .retain(
            &mut fresh,
            &selected("CHANGED_PROVIDER_EVIDENCE"),
            None,
            soon(),
        )
        .expect("retain changed answer");
    assert_ne!(
        lsp_search_query::snapshot(&first_query),
        lsp_search_query::snapshot(&next(&fresh))
    );
    assert!(
        !first.to_string().contains("PROVIDER_EVIDENCE"),
        "private raw evidence stays in owned state"
    );
    let restored = ContinuationAnswers::new(
        CacheConfig::derived(),
        Some(dir.path().into()),
        "policy".into(),
    );
    let (native, original, _) = restored
        .open(first_query.clone())
        .expect("original continuation");
    assert_eq!(lsp_search_query::snapshot(&native), Some("lsp-v1:selected"));
    assert_eq!(raw(&original), raw(&selected("FIRST_PROVIDER_EVIDENCE")));
    assert_eq!(
        raw(&restored.open(next(&fresh)).expect("new continuation").1),
        raw(&selected("CHANGED_PROVIDER_EVIDENCE"))
    );
    let other_policy = ContinuationAnswers::new(
        CacheConfig::derived(),
        Some(dir.path().into()),
        "other-policy".into(),
    );
    assert!(
        matches!(other_policy.open(first_query.clone()), Err(failure) if failure.code == ErrorCode::ResponseSnapshotExpired)
    );
    let mut changed = lsp_search_query::to_row(&first_query);
    changed["symbolName"] = json!("different");
    assert!(
        matches!(restored.open(serde_json::from_value(changed).expect("changed query")), Err(failure) if failure.code == ErrorCode::InvalidInput)
    );
    let (_, fresh, _) = restored.open(query()).expect("fresh query");
    assert_eq!(
        raw(&fresh),
        json!({}),
        "fresh requests never load saved provider evidence"
    );
}

#[test]
fn retention_failure_refuses_progress_and_incidental_objects_are_not_continuations() {
    let storage = tempfile::tempdir().unwrap();
    let refused = ContinuationAnswers::new(
        CacheConfig { disk_bytes: 0 },
        Some(storage.path().into()),
        "policy".into(),
    );
    assert!(
        matches!(refused.retain(&mut row(), &selected("evidence"), None, soon()), Err(failure) if failure.code == ErrorCode::RequestFailed)
    );
    let mut incidental =
        json!({"status":"success","unrelatedProviderData":row()["next"]["nextPage"].clone()});
    let unchanged = incidental.clone();
    refused
        .retain(&mut incidental, &selected("evidence"), None, soon())
        .expect("no declared continuation");
    assert_eq!(incidental, unchanged);
    let mut related = row();
    related["next"]["nextPage"]["kind"] = json!("related");
    let unchanged = related.clone();
    refused
        .retain(&mut related, &selected("evidence"), None, soon())
        .expect("related calls do not own selected pages");
    assert_eq!(related, unchanged);
}

const TOKEN: &str = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";

fn answered(value: Value) -> ResponseScope {
    ResponseScope {
        generation: "source-revision".into(),
        answers: Some(Arc::new(Mutex::new(
            serde_json::from_value(json!({ "provider-request": value })).expect("answers"),
        ))),
        ..Default::default()
    }
}

/// Every byte the store wrote under `dir` (inflating `OCZ1` frames), as text.
fn stored_bytes(dir: &std::path::Path) -> String {
    let mut text = String::new();
    for entry in std::fs::read_dir(dir).expect("store directory").flatten() {
        let path = entry.path();
        if path.is_dir() {
            text.push_str(&stored_bytes(&path));
        } else {
            let raw = std::fs::read(&path).expect("stored file");
            if path.extension().and_then(|e| e.to_str()) == Some("entry") {
                let newline = memchr::memchr(b'\n', &raw).expect("header newline");
                assert_eq!(
                    raw.get(newline + 1..newline + 5),
                    Some(b"OCZ1".as_slice()),
                    "LspAnswers entry must be OCZ1-framed"
                );
            }
            let inflated = octocode_runtime_base::test_support::stored_bytes(raw);
            text.push_str(&String::from_utf8_lossy(&inflated));
        }
    }
    text
}

/// A later page renders from the server's answers as written, as the
/// first page did: the store holds no credential (the gated bytes), the
/// server's own bytes of what the gate rewrote stay in this process, and a
/// store read after a restart restarts the request.
#[test]
fn retained_answers_hold_no_credential_and_replay_the_answer_as_written() {
    let dir = tempfile::tempdir().expect("directory");
    let store = ContinuationAnswers::new(
        CacheConfig::derived(),
        Some(dir.path().into()),
        "policy".into(),
    );
    let hover = json!({"contents":{"kind":"markdown","value":format!("const token = \"{TOKEN}\"")},"range":{"start":{"line":0,"character":6},"end":{"line":0,"character":11}}});
    let mut first = row();
    store
        .retain(&mut first, &answered(hover.clone()), None, soon())
        .expect("text evidence is retained");
    assert!(
        !stored_bytes(dir.path()).contains(TOKEN),
        "no credential reaches the store"
    );
    let replayed = raw(&store.open(next(&first)).expect("continuation").1);
    assert_eq!(
        replayed,
        json!({ "provider-request": hover }),
        "a later page renders from the answer as written"
    );
    let restarted = ContinuationAnswers::new(
        CacheConfig::derived(),
        Some(dir.path().into()),
        "policy".into(),
    );
    let expired = restarted.open(next(&first)).map(|_| ());
    assert!(
        matches!(&expired, Err(failure) if failure.code == ErrorCode::ResponseSnapshotExpired),
        "{expired:?}"
    );
}

/// Protocol data a later page sends back to the server keeps the server's
/// bytes for that page, though the gate rewrites them (a credential in a
/// hierarchy item, or a JDT handle that spells `key="L…"`): the store holds
/// only the gated bytes, the server's stay in this process, and a store read
/// after a restart restarts the request. No continuation is refused for it.
#[test]
fn protocol_data_the_gate_rewrites_is_held_in_process_and_never_stored() {
    let range = json_fixture(
        r#"{
            "start": {"line": 0, "character": 0},
            "end": {"line": 0, "character": 4}
        }"#,
    );
    for (answer, secret) in [
        (
            json!([{"name":"load","kind":12,"uri":"file:///repo/a.ts","range":range,"selectionRange":range,"detail":format!("token = \"{TOKEN}\"")}]),
            TOKEN,
        ),
        (
            json!([{"name":"load","kind":12,"location":{"uri":"file:///repo/a.ts","range":range},"data":{"token":TOKEN}}]),
            TOKEN,
        ),
    ] {
        let dir = tempfile::tempdir().expect("directory");
        let store = ContinuationAnswers::new(
            CacheConfig::derived(),
            Some(dir.path().into()),
            "policy".into(),
        );
        let mut first = row();
        store
            .retain(&mut first, &answered(answer.clone()), None, soon())
            .unwrap_or_else(|error| panic!("{answer}: {error:?}"));
        if secret == TOKEN {
            assert!(
                !stored_bytes(dir.path()).contains(TOKEN),
                "no credential reaches the store: {answer}"
            );
        }
        let replayed = raw(&store.open(next(&first)).expect("continuation").1);
        assert_eq!(
            replayed,
            json!({ "provider-request": answer }),
            "the server gets its own bytes back"
        );
        let restarted = ContinuationAnswers::new(
            CacheConfig::derived(),
            Some(dir.path().into()),
            "policy".into(),
        );
        let expired = restarted.open(next(&first)).map(|_| ());
        assert!(
            matches!(&expired, Err(failure) if failure.code == ErrorCode::ResponseSnapshotExpired),
            "{answer}: {expired:?}"
        );
    }
}

/// The `.entry` files under `dir`, at any depth.
fn entries(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir)
        .expect("store directory")
        .flatten()
        .map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                entries(&path)
            } else {
                usize::from(path.extension().and_then(|e| e.to_str()) == Some("entry"))
            }
        })
        .sum()
}

/// A page's answers are stored once however many continuations it issues,
/// each continuation naming them by digest; a later page that recorded
/// nothing new since its open stores only its own continuation.
#[test]
fn a_page_stores_its_answers_once_for_all_its_continuations() {
    let dir = tempfile::tempdir().expect("directory");
    let store = ContinuationAnswers::new(
        CacheConfig::derived(),
        Some(dir.path().into()),
        "policy".into(),
    );
    let mut two = row();
    let mut third = two["next"]["nextPage"].clone();
    third["input"]["queries"][0]["page"] = json!(3);
    two["next"]["thirdPage"] = third;
    store
        .retain(&mut two, &selected("ONCE_STORED_EVIDENCE"), None, soon())
        .expect("retain");
    assert_ne!(
        two["next"]["nextPage"]["input"]["queries"][0]["snapshot"],
        two["next"]["thirdPage"]["input"]["queries"][0]["snapshot"],
        "each continuation is its own snapshot"
    );
    assert_eq!(
        stored_bytes(dir.path())
            .matches("ONCE_STORED_EVIDENCE")
            .count(),
        1,
        "the answers are written once"
    );
    assert_eq!(
        entries(dir.path()),
        3,
        "two continuations and one answers blob"
    );

    let (_, scope, opened) = store.open(next(&two)).expect("continuation");
    let mut later = row();
    later["next"]["nextPage"]["input"]["queries"][0]["page"] = json!(4);
    store
        .retain(&mut later, &scope, opened.as_ref(), soon())
        .expect("retain unchanged");
    assert_eq!(
        entries(dir.path()),
        4,
        "only the new continuation is written"
    );
    let (_, replayed, _) = store.open(next(&later)).expect("later continuation");
    assert_eq!(raw(&replayed), raw(&selected("ONCE_STORED_EVIDENCE")));
}

/// O9: Clean `ProviderAnswers` borrow without cloning in `sealed()`, while
/// secret-bearing answers still take the owned redaction + `held` path, and
/// streaming `CountingHashWriter` produces the exact same blob digest as
/// `json_sha256(&(&gated, &held))`.
#[test]
fn sealed_borrows_clean_answers_without_cloning_and_matches_streaming_blob_digest() {
    let clean: ProviderAnswers = serde_json::from_value(json!({
        "k1": {"name": "alpha", "range": {"start": {"line": 1, "character": 0}}}
    }))
    .expect("clean answers");
    let (gated, held) = sealed(&clean).expect("sealed clean");
    assert!(
        matches!(gated, std::borrow::Cow::Borrowed(_)),
        "clean answers must borrow without cloning"
    );
    assert!(held.is_empty());

    let mut writer = CountingHashWriter::default();
    writer.hasher.update(b"[");
    serde_json::to_writer(&mut writer, gated.as_ref()).expect("gated");
    let gated_bytes = writer.bytes;
    writer.hasher.update(b",");
    serde_json::to_writer(&mut writer, &held).expect("held");
    writer.hasher.update(b"]");
    let streamed = hex::encode(writer.hasher.finalize());
    let expected = octocode_runtime_base::digest::json_sha256(
        &serde_json::to_value((gated.as_ref(), &held)).expect("tuple value"),
    );
    assert_eq!(streamed, expected);
    assert_eq!(
        gated_bytes,
        octocode_engine::json_size::bytes(gated.as_ref()).expect("size")
    );

    let dirty: ProviderAnswers = serde_json::from_value(json!({
        "k1": {"contents": format!("const token = \"{TOKEN}\"")}
    }))
    .expect("dirty answers");
    let (dirty_gated, dirty_held) = sealed(&dirty).expect("sealed dirty");
    assert!(
        matches!(dirty_gated, std::borrow::Cow::Owned(_)),
        "secret-bearing answers must produce owned gated copy"
    );
    assert!(!dirty_held.is_empty());
}
