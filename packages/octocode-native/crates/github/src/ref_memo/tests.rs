use super::*;
use crate::ProviderErrorKind;

/// An error a batch recorded for a ref names the repository as the row
/// that reads it spells it: another spelling resolves for itself.
#[tokio::test]
async fn a_recorded_ref_error_serves_only_the_spelling_it_named() {
    let memo = RefMemo::new();
    let error = ProviderError::new(ProviderErrorKind::NotFound, "Repository A/B not found");
    memo.record_ref("A", "B", None, Err(error));
    memo.refs_known();
    assert!(memo.resolved_ref("A", "B", None).await.is_some());
    assert!(memo.resolved_ref("a", "b", None).await.is_none());
}

/// A reader waits until the refs are known, and a memo settled without
/// an answer leaves the reader to resolve for itself.
#[tokio::test]
async fn a_reader_waits_for_the_refs_and_a_settled_memo_without_one_answers_none() {
    let memo = std::sync::Arc::new(RefMemo::new());
    let reader = tokio::spawn({
        let memo = memo.clone();
        async move { memo.resolved_ref("a", "b", Some("main")).await }
    });
    tokio::task::yield_now().await;
    assert!(!reader.is_finished(), "the reader waits for the refs");
    drop(SettleOnDrop(memo));
    assert!(reader.await.expect("reader").is_none());
}

#[tokio::test]
async fn repository_page_memo_serves_ok_case_insensitively_and_error_by_exact_spelling() {
    let ok_memo = RefMemo::new();
    ok_memo.record_repository_page(
        "Octo",
        "Repo",
        Ok(ResponsePage {
            status: 200,
            headers: reqwest::header::HeaderMap::new(),
            body: bytes::Bytes::from_static(br#"{"default_branch":"main"}"#),
            next: None,
            redirected: false,
        }),
    );
    ok_memo.refs_known();
    assert!(ok_memo.repository_page("octo", "repo").await.is_some());

    let err_memo = RefMemo::new();
    let error = ProviderError::new(
        ProviderErrorKind::NotFound,
        "Repository Octo/Repo not found",
    );
    err_memo.record_repository_page("Octo", "Repo", Err(error));
    err_memo.refs_known();
    assert!(err_memo.repository_page("Octo", "Repo").await.is_some());
    assert!(err_memo.repository_page("octo", "repo").await.is_none());
}
