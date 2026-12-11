use super::*;
use serde_json::json;

#[test]
fn strip_cache_extension_downgrades_1h_ttl_then_clears_all_four_anthropic_tiers() {
    let mut body = json!({
        "cache_control": {"type": "ephemeral", "ttl": "1h"},
        "system": [{"type": "text", "text": "sys", "cache_control": {"type": "ephemeral", "ttl": "1h"}}],
        "tools": [{"name": "search", "cache_control": {"type": "ephemeral", "ttl": "1h"}}],
        "messages": [
            {"role": "user", "content": [{"type": "text", "text": "note", "cache_control": {"type": "ephemeral", "ttl": "1h"}}]},
            {"role": "user", "content": "prompt"}
        ]
    });
    assert!(strip_cache_extension(&mut body));
    for ptr in [
        "/cache_control",
        "/system/0/cache_control",
        "/tools/0/cache_control",
        "/messages/0/content/0/cache_control",
    ] {
        assert_eq!(body.pointer(ptr), Some(&json!({"type": "ephemeral"})));
    }
    assert!(strip_cache_extension(&mut body));
    assert!(!body.to_string().contains("cache_control"));
    assert!(!strip_cache_extension(&mut body));
}

#[test]
fn transient_eof_before_headers_retries_and_recovers() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let req = crate::direct::tests::request(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        Wire::OpenAiChat,
    );
    let srv = std::thread::spawn(move || {
        drop(listener.accept().unwrap()); // Simulate transient connection reset before HTTP status
        let ok = json!({"choices":[{"finish_reason":"stop","message":{"content":"recovered"}}]});
        crate::direct::tests::model_turn(&listener, &ok);
    });
    assert_eq!(
        send(&req, &Mutex::new(State::default())).unwrap(),
        "recovered"
    );
    srv.join().unwrap();
}

/// Retries follow the provider: its `x-should-retry` first, its `Retry-After` kept whole, and
/// a spent balance never repeated; otherwise network failures, timeouts, conflicts, rate
/// limits and server errors back off 1, 2, 4 and 8 seconds.
#[test]
fn retries_follow_the_providers_answer_and_back_off_without_a_cap() {
    let status = |code, should_retry, out_of_credit, retry_after_ms| HttpStatus {
        status: code,
        should_retry,
        out_of_credit,
        retry_after_ms,
        ..Default::default()
    };
    for code in [0, 408, 409, 429, 500, 502, 503, 504, 529] {
        assert_eq!(
            retry::wait_ms(&status(code, None, false, None), 2),
            Some(1_000),
            "{code}"
        );
    }
    let backoff: Vec<_> = (2..=MAX_ATTEMPTS)
        .map(|attempt| retry::wait_ms(&status(503, None, false, None), attempt).unwrap())
        .collect();
    assert_eq!(backoff, [1_000, 2_000, 4_000, 8_000]);
    assert_eq!(
        retry::wait_ms(&status(429, None, false, Some(30_000)), 2),
        Some(30_000)
    );
    assert_eq!(retry::wait_ms(&status(429, None, true, None), 2), None);
    assert_eq!(
        retry::wait_ms(&status(500, Some(false), false, None), 2),
        None
    );
    assert_eq!(
        retry::wait_ms(&status(400, Some(true), false, None), 2),
        Some(1_000)
    );
    assert_eq!(retry::wait_ms(&status(400, None, false, None), 2), None);
}

/// A request that got no answer at all (refused, unreachable, timed out) says so: it is not a
/// bad status line, and the turn's error tells the person where to look.
#[test]
fn no_response_says_the_provider_was_not_reached() {
    let message = HttpStatus::default().to_string();
    assert!(
        message.starts_with("No response from the provider"),
        "{message}"
    );
}
