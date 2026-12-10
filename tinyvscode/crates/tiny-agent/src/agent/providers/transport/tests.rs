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
