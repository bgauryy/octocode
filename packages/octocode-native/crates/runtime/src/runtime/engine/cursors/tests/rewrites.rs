//! A handle names its content, and evidence its digest: an output that issues
//! work already retained restarts its lifetime and writes nothing again.
use super::*;
use octocode_github::{ProviderAnswer, ProviderEvidence};

fn persistent(dir: &std::path::Path) -> Registry {
    Registry::scoped(
        CacheConfig::derived(),
        Some(dir.to_path_buf()),
        String::from("policy").into(),
    )
}

fn issue_pages(registry: &Registry, pages: std::ops::Range<usize>) -> Vec<String> {
    let mut pending = registry.pending([5; 32], Some("user".into()));
    let tokens = pages.map(|page| insert_page(&mut pending, page)).collect();
    registry.retain(pending, &context()).expect("retained");
    tokens
}

#[test]
fn an_output_issuing_retained_handles_again_writes_none_of_them() {
    let dir = tempfile::tempdir().expect("dir");
    let registry = persistent(dir.path());
    let first = issue_pages(&registry, 0..3);
    let written = registry.store.disk_writes();
    assert_eq!(written, first.len(), "each new handle is written once");
    let again = issue_pages(&registry, 0..3);
    assert_eq!(again, first, "the same work has the same handles");
    assert_eq!(
        registry.store.disk_writes(),
        written,
        "a repeat restarts the handles' lifetime without rewriting them"
    );
    // A new process (no memory tier) finds the handles where they were.
    registry.clear_memory();
    let again = issue_pages(&registry, 0..3);
    assert_eq!(registry.store.disk_writes(), written);
    for token in &again {
        assert!(registry.open(ToolId::LocalSearch, token, [5; 32]).is_ok());
    }
    // New work beside it is written; the retained work is not.
    issue_pages(&registry, 2..4);
    assert_eq!(registry.store.disk_writes(), written + 1);
}

#[test]
fn a_handle_issued_under_another_github_identity_is_rewritten() {
    let dir = tempfile::tempdir().expect("dir");
    let registry = persistent(dir.path());
    let token = issue_pages(&registry, 0..1).remove(0);
    let written = registry.store.disk_writes();
    let mut pending = registry.pending([5; 32], Some("someone-else".into()));
    assert_eq!(insert_page(&mut pending, 0), token);
    registry.retain(pending, &context()).expect("retained");
    assert_eq!(registry.store.disk_writes(), written + 1);
    let opened = registry
        .open(ToolId::LocalSearch, &token, [5; 32])
        .expect("opens");
    assert_eq!(opened.github_identity(), Some("someone-else"));
}

fn evidence(body: &str) -> ProviderEvidence {
    ProviderEvidence {
        answers: vec![ProviderAnswer {
            request: "GET https://x/search".into(),
            status: 200,
            headers: vec![("etag".into(), "\"e\"".into())],
            body: body.into(),
            next: None,
            not_found: None,
        }],
        notes: Default::default(),
    }
}

fn issue_with_evidence(registry: &Registry, observed: ProviderEvidence) -> String {
    let mut pending = registry.pending([6; 32], Some("user".into()));
    pending.own_evidence(ToolId::GhSearchRepo, observed);
    let token = pending.insert(
        ToolId::GhSearchRepo,
        json!({"keywords": ["x"]}),
        SavedWork::ToolResume { index: Some(0) },
    );
    registry.retain(pending, &context()).expect("retained");
    token
}

#[test]
fn evidence_observed_again_is_retained_once() {
    let dir = tempfile::tempdir().expect("dir");
    let registry = persistent(dir.path());
    let token = issue_with_evidence(&registry, evidence(r#"{"items":[1]}"#));
    let written = registry.evidence.disk_writes();
    assert_eq!(written, 1);
    registry.clear_memory();
    assert_eq!(
        issue_with_evidence(&registry, evidence(r#"{"items":[1]}"#)),
        token
    );
    assert_eq!(
        registry.evidence.disk_writes(),
        written,
        "evidence is named by its digest: the same answers are not stored again"
    );
    let opened = registry
        .open(ToolId::GhSearchRepo, &token, [6; 32])
        .expect("opens");
    let (_, kept) = registry.evidence(&opened).expect("evidence");
    assert_eq!(kept.answers[0].body.as_str(), r#"{"items":[1]}"#);
    issue_with_evidence(&registry, evidence(r#"{"items":[2]}"#));
    assert_eq!(registry.evidence.disk_writes(), written + 1);
}

/// A call no one GitHub identity stands behind still issues its work: the
/// handle opens, owns no answer a GitHub identity read, and is bound to none,
/// even where an earlier output issued it with both.
#[test]
fn disowned_evidence_is_neither_stored_nor_replayed() {
    let dir = tempfile::tempdir().expect("dir");
    let registry = persistent(dir.path());
    let token = issue_with_evidence(&registry, evidence(r#"{"items":[1]}"#));
    let written = registry.evidence.disk_writes();
    let mut pending = registry.pending([6; 32], Some("user".into()));
    pending.own_evidence(ToolId::GhSearchRepo, evidence(r#"{"items":[2]}"#));
    let again = pending.insert(
        ToolId::GhSearchRepo,
        json!({"keywords": ["x"]}),
        SavedWork::ToolResume { index: Some(0) },
    );
    assert_eq!(again, token);
    pending.disown_evidence(Some("user".into()));
    registry.retain(pending, &context()).expect("retained");
    assert_eq!(registry.evidence.disk_writes(), written);
    let opened = registry
        .open(ToolId::GhSearchRepo, &token, [6; 32])
        .expect("opens");
    assert_eq!(opened.github_identity(), None);
    assert_eq!(opened.member().input, json!({"keywords": ["x"]}));
    assert!(registry.evidence(&opened).is_none());
}

/// A saved page holds what one identity read. When that identity is no longer
/// the call's by the time the page's handle is kept, the handle still names
/// it, so no other identity opens the page.
#[test]
fn a_disowned_saved_page_stays_bound_to_the_identity_that_read_it() {
    let dir = tempfile::tempdir().expect("dir");
    let registry = persistent(dir.path());
    let mut pending = registry.pending([6; 32], None);
    let token = pending.insert(
        ToolId::GhSearchRepo,
        json!({"keywords": ["x"]}),
        SavedWork::ResponsePage {
            shape: Box::default(),
            cursor: Cursor {
                key: [2; 32],
                digest: [3; 32],
                length: 600,
                offset: 1,
            },
            index: None,
            rows: None,
        },
    );
    pending.disown_evidence(Some("user".into()));
    registry.retain(pending, &context()).expect("retained");
    let opened = registry
        .open(ToolId::GhSearchRepo, &token, [6; 32])
        .expect("opens");
    assert_eq!(opened.github_identity(), Some("user"));
}

/// Rows whose walks a reply hoists into one handle leave nothing naming their
/// own handles: the output retains the one handle it names.
#[test]
fn hoisted_row_walks_retain_only_the_handle_the_reply_names() {
    let dir = tempfile::tempdir().expect("dir");
    let registry = persistent(dir.path());
    let mut pending = registry.pending([5; 32], None);
    let rows = (0..3)
        .map(|index| {
            pending.insert(
                ToolId::LocalSearch,
                json!({"queries": [{"path": format!("src/{index}"), "page": 2}]}),
                SavedWork::ToolResume { index: Some(index) },
            )
        })
        .collect::<Vec<_>>();
    let combined = pending
        .walk_handle(ToolId::LocalSearch, &rows)
        .expect("one handle continues every row");
    // A row's own handle still named elsewhere in the reply stays.
    let output = json!({
        "next": {"tool": "localSearch", "input": {"cursor": combined}},
        "results": [{"data": {"note": rows[2]}}],
    });
    pending.forget_unnamed(&rows, &output);
    registry.retain(pending, &context()).expect("retained");
    assert_eq!(registry.store.disk_writes(), 2);
    assert!(
        registry
            .open(ToolId::LocalSearch, &combined, [5; 32])
            .is_ok()
    );
    assert!(
        registry
            .open(ToolId::LocalSearch, &rows[2], [5; 32])
            .is_ok()
    );
    assert_eq!(
        registry.open(ToolId::LocalSearch, &rows[0], [5; 32]).err(),
        Some(Refusal::NotRetained)
    );
}
