use super::*;
use crate::classification::gate;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};
mod failures;
mod retries;
mod stall;

fn test_budget(timeout: Duration) -> RequestBudget {
    budget(
        Instant::now() + timeout,
        octocode_io::cancellation::Cancellation::new(),
    )
}

/// A fresh gate per test so shared cooldowns never leak across tests.
fn fresh_gate(limit: usize) -> GateLease {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    gate::lease(
        &format!("test://transport-{}", NEXT.fetch_add(1, Ordering::Relaxed)),
        limit,
    )
}

const OK_BODY: &str = r#"{"model":"m","answers":{},"usage":{}}"#;

fn body(request: &Value) -> bytes::Bytes {
    serde_json::to_vec(request).unwrap().into()
}

async fn send(
    server: &str,
    timeout: Duration,
    retries: u32,
    lease: &GateLease,
) -> Result<Value, ClassificationError> {
    post(
        body(&json!({})),
        reqwest::header::HeaderMap::new(),
        &SecretString::from("test-key".to_owned()),
        endpoint(server, "v1/systemone").unwrap(),
        &test_budget(timeout),
        retries,
        lease,
    )
    .await
    .map(|(body, _, _)| body)
}

/// One successful provider answer, expected exactly once.
async fn mount_ok_once(server: &MockServer) {
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(OK_BODY))
        .expect(1)
        .mount(server)
        .await;
}

#[test]
fn classification_error_stays_compact() {
    assert!(std::mem::size_of::<ClassificationError>() <= 96);
}

/// A request body is sent gzip-compressed (one layer, as the provider takes
/// it) when it is past one initial congestion window to a remote host; a
/// smaller body, or any body to a loopback host, goes as it is.
#[test]
fn a_large_body_to_a_remote_host_is_sent_gzip_compressed() {
    use std::io::Read as _;
    let remote = Url::parse("https://api.typesafe.ai/v1/systemone").unwrap();
    let loopback = Url::parse("http://127.0.0.1:9/v1/systemone").unwrap();
    let large = bytes::Bytes::from(
        serde_json::to_vec(&json!({"state": "Entry: the job copied records.\n".repeat(2_000)}))
            .unwrap(),
    );
    assert!(large.len() > COMPRESS_FROM);
    let (sent, headers) = compressed(large.clone(), reqwest::header::HeaderMap::new(), &remote);
    assert_eq!(headers[reqwest::header::CONTENT_ENCODING], "gzip");
    assert!(sent.len() < large.len());
    let mut plain = Vec::new();
    flate2::read::GzDecoder::new(&sent[..])
        .read_to_end(&mut plain)
        .unwrap();
    assert_eq!(plain, large);
    let small = body(&json!({"state": "short"}));
    for (bytes, endpoint) in [(small, &remote), (large.clone(), &loopback)] {
        let (sent, headers) =
            compressed(bytes.clone(), reqwest::header::HeaderMap::new(), endpoint);
        assert_eq!(sent, bytes);
        assert!(headers.get(reqwest::header::CONTENT_ENCODING).is_none());
    }
}
