//! Synchronous content preparation must not occupy the asynchronous worker.
use super::*;
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

#[derive(Clone, Default)]
struct ThreadScan(Arc<Mutex<Vec<ThreadId>>>);

impl ContentScan for ThreadScan {
    fn sanitize(&self, text: &str, _: &Path) -> Result<(String, Vec<String>), (ErrorCode, String)> {
        self.0
            .lock()
            .expect("record scanning thread")
            .push(std::thread::current().id());
        Ok((text.to_owned(), Vec::new()))
    }
}

#[tokio::test(flavor = "current_thread")]
async fn unclassified_content_is_shaped_away_from_the_async_worker() {
    let server = MockServer::builder().start().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/plain-worker.txt",
        200,
        json!({"type":"file","encoding":"base64","content":STANDARD.encode("worker-bound source\n")}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let query = serde_json::from_value(json!({
        "owner":"a", "repo":"b", "path":"plain-worker.txt", "ref":sha
    }))
    .expect("query");
    let main_thread = std::thread::current().id();
    let scan = ThreadScan::default();
    let result = execute(
        &provider,
        &query,
        &default_context(),
        Some(50_000),
        Shaping {
            security: scan.clone(),
            context: test_context(),
        },
        &|_| false,
        &mut None,
    )
    .await
    .expect("read")
    .expect("not withheld");
    assert_eq!(result.file.content.status, ReadStatus::Success);
    let scanning_threads = scan.0.lock().expect("scanning threads");
    assert!(!scanning_threads.is_empty(), "source was scanned");
    assert!(
        scanning_threads.iter().all(|id| *id != main_thread),
        "plain content shaping must run on a blocking worker"
    );
}

/// The shaped row is immutable. Keeping two readers alive distinguishes sharing
/// the content from a fresh allocation with the same text.
#[tokio::test]
async fn pinned_readers_share_the_shaped_content() {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/kept-worker.txt",
        200,
        json!({"type":"file","encoding":"base64","content":STANDARD.encode("shared source\n")}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let query = serde_json::from_value(json!({
        "owner":"a","repo":"b","path":"kept-worker.txt",
        "ref":"0123456789abcdef0123456789abcdef01234567"
    }))
    .expect("query");
    let read = async || {
        execute_with(
            &provider,
            &query,
            &default_context(),
            Some(50_000),
            Shaping {
                security: octocode_runtime_base::security::ContentSecurity::new(),
                context: test_context(),
            },
            (&|_| false, &RegexFallback::Allowed),
            &mut None,
        )
        .await
        .expect("read")
        .expect("not withheld")
    };
    let first = read().await;
    let second = read().await;
    let a = first.file.content.content.as_deref().expect("text");
    let b = second.file.content.content.as_deref().expect("text");
    assert!(a.contains("shared source"));
    assert!(std::ptr::eq(a, b), "repeated read copied the shaped text");
}

#[test]
fn shaped_identity_tracks_source_bytes_and_selectors_not_transport_overhead() {
    let scan = octocode_runtime_base::security::ContentSecurity::new();
    let fetched = Fetched {
        window: Some(1000),
        renamed_warning: None,
        symlink_target: None,
        fallback: RegexFallback::Allowed,
    };
    let mut response = octocode_github::ContentResponse {
        bytes: "same".into(),
        resolved_ref: "a".repeat(40),
        raw_response_bytes: 100,
        blob: Some("c".repeat(40)),
    };
    let key = |response: &octocode_github::ContentResponse, pattern: &str| {
        let query = serde_json::from_value(
            json!({"owner":"o","repo":"r","path":"x.rs","matchString":[pattern]}),
        )
        .expect("query");
        shaped_key(&query, response, &fetched, &scan)
            .expect("cacheable")
            .0
    };
    let original = key(&response, "sensitive-query");
    response.raw_response_bytes += 1;
    assert_eq!(original, key(&response, "sensitive-query"));
    assert!(!original.contains("sensitive-query"));
    assert_ne!(original, key(&response, "another"));
    response.bytes = "else".into();
    assert_ne!(original, key(&response, "sensitive-query"));
}

#[tokio::test]
async fn shaped_memo_does_not_keep_failed_selections() {
    let server = MockServer::builder().start().await;
    mount_json(
        &server,
        "/api/v3/repos/a/b/contents/retry-selection.txt",
        200,
        json!({"type":"file","encoding":"base64","content":STANDARD.encode("short\n")}),
    )
    .await;
    let provider = mock_provider(&server, RetryPolicy::default());
    let q = serde_json::from_value(json!({"owner":"a","repo":"b","path":"retry-selection.txt",
      "ref":"0123456789abcdef0123456789abcdef01234567","ranges":[{"startLine":10,"endLine":11}]}))
    .expect("query");
    let read = async || {
        execute_with(
            &provider,
            &q,
            &default_context(),
            Some(50_000),
            Shaping {
                security: octocode_runtime_base::security::ContentSecurity::new(),
                context: test_context(),
            },
            (&|_| false, &RegexFallback::Allowed),
            &mut None,
        )
        .await
        .expect("transport")
        .expect("permitted")
    };
    let first = read().await;
    let second = read().await;
    assert_eq!(first.file.content.status, ReadStatus::Error);
    assert_eq!(second.file.content.status, ReadStatus::Error);
    assert!(!Arc::ptr_eq(&first, &second));
}
