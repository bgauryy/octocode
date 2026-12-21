use super::BUILT;
use futures_util::StreamExt;
use serde_json::json;
use std::cell::Cell;

/// Split requests are built as a sender takes them: a sender that keeps
/// `cap` requests in flight holds at most `cap` built requests at once,
/// however many questions the evaluation asks.
#[test]
fn split_requests_are_built_as_they_are_sent() {
    let provider = super::super::provider();
    let state = json!({"text": "evidence ".repeat(200)});
    let questions = (0..9)
        .map(|at| json!({"type": "noul", "instructions": format!("Question {at}?")}))
        .collect::<Vec<_>>();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    for cap in [1, 3] {
        let built = || BUILT.with(Cell::get);
        let start = built();
        let (done, peak) = (Cell::new(0_usize), Cell::new(0_usize));
        let singles = provider.build_singles(&state, &questions, "m", &|_| None);
        let sent = runtime.block_on(
            futures_util::stream::iter(singles)
                .map(|request| {
                    peak.set(peak.get().max(built() - start - done.get()));
                    let done = &done;
                    async move {
                        tokio::task::yield_now().await;
                        drop(request);
                        done.set(done.get() + 1);
                    }
                })
                .buffered(cap)
                .count(),
        );
        assert_eq!(sent, questions.len());
        assert!(
            peak.get() <= cap,
            "{} requests held at once with {cap} in flight",
            peak.get()
        );
    }
}

/// The selected image payload is already owned by the request builder.
/// Transferring it through screening and splitting must not copy its bytes.
#[test]
fn splitting_a_request_moves_an_unchanged_image_into_its_question() {
    let provider = super::super::provider();
    let state = json!("example");
    let questions = [json!({"type":"noul"}), json!({"type":"box"})];
    let address = Cell::new(std::ptr::null());
    let mut singles = provider.build_singles(&state, &questions, "model", &|question| {
        if question["type"] != "box" {
            return None;
        }
        let image = json!({"photo":{"type":"image","format":"png","data_base64":"aW1hZ2U="}});
        address.set(image["photo"]["data_base64"].as_str().unwrap().as_ptr());
        Some(image)
    });
    assert!(singles.next().unwrap().get("assets").is_none());
    let image = singles.next().unwrap();
    let bytes = image["assets"]["photo"]["data_base64"].as_str().unwrap();
    assert_eq!(bytes, "aW1hZ2U=");
    assert_eq!(bytes.as_ptr(), address.get());
}
