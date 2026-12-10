use super::*;
use crate::client::transport::{Frame, read_frame, write_loop};
use std::io::{BufReader, Cursor};

fn replies(outbox: Outbox, queue: crate::client::transport::Queue) -> Vec<Value> {
    drop(outbox);
    let mut bytes = Vec::new();
    write_loop(&mut bytes, queue, || {});
    let mut reader = BufReader::new(Cursor::new(bytes));
    let mut result = Vec::new();
    while let Frame::Message(value) = read_frame(&mut reader, MAX_MESSAGE_BYTES) {
        result.push(value);
    }
    result
}

#[test]
fn replies_preserve_string_ids_and_answer_exactly_once_or_refuse_on_drop() {
    let (outbox, queue) = Outbox::new();
    ServerReply::new(json!("choose"), outbox.clone(), "window/showMessageRequest")
        .answer(json!({"title":"Reload","extra":true}));
    drop(ServerReply::new(
        json!(42),
        outbox.clone(),
        "workspace/applyEdit",
    ));
    let result = replies(outbox, queue);
    assert_eq!(result.len(), 2);
    assert_eq!(result[0]["id"], "choose");
    assert_eq!(result[0]["result"]["extra"], true);
    assert_eq!(result[1]["result"]["applied"], false);
}

#[test]
fn inbox_coalesces_wakes_bounds_floods_and_reports_loss() {
    let inbox = EventInbox::default();
    let mut wakes = 0;
    for _ in 0..1000 {
        wakes += usize::from(inbox.push(ServerEvent {
            method: "window/logMessage".into(),
            params: json!({"message":"log"}),
            reply: None,
            cancel: None,
        }));
    }
    let (events, dropped) = inbox.drain();
    assert_eq!(wakes, 1);
    assert_eq!(events.len() + dropped, 1000);
    assert!(dropped > 0);
    assert_eq!(inbox.drain().1, 0);
    assert!(inbox.push(ServerEvent {
        method: "window/showMessage".into(),
        params: Value::Null,
        reply: None,
        cancel: None
    }));
}

#[test]
fn progress_cancel_uses_the_original_token() {
    let (outbox, queue) = Outbox::new();
    ProgressCancel {
        token: json!("index-1"),
        outbox: outbox.clone(),
    }
    .cancel();
    let result = replies(outbox, queue);
    assert_eq!(result[0]["method"], "window/workDoneProgress/cancel");
    assert_eq!(result[0]["params"]["token"], "index-1");
}

#[test]
fn oversized_event_is_disclosed_and_its_interaction_is_refused() {
    let (outbox, queue) = Outbox::new();
    let inbox = EventInbox::default();
    assert!(inbox.push(ServerEvent {
        method: "workspace/applyEdit".into(),
        params: json!({"message":"x".repeat(MAX_MESSAGE_BYTES)}),
        reply: Some(ServerReply::new(
            json!("large"),
            outbox.clone(),
            "workspace/applyEdit"
        )),
        cancel: None,
    }));
    let (events, dropped) = inbox.drain();
    assert!(events.is_empty());
    assert_eq!(dropped, 1);
    assert_eq!(replies(outbox, queue)[0]["result"]["applied"], false);
}
