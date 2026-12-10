//! A Responses tool turn against a fake server: each round's output items, the reasoning with
//! its `encrypted_content` among them, go back unchanged and in order, and each tool result is a
//! `function_call_output` naming its call's `call_id`.

use super::*;
use crate::agent::providers::responses::{assistant_row, tests::reply};

/// The model side of [`super::run_workspace_turn`] on the Responses wire.
pub(super) fn exercise(model: &TcpListener) {
    let read = reply(
        &[(
            "first",
            "search",
            json!({"action":"read","path":"notes.txt"}),
        )],
        "Checking the buffer.",
    );
    let begin = model_turn(model, &read);
    assert_eq!(begin["store"], false);
    assert_eq!(begin["include"], json!(["reasoning.encrypted_content"]));
    assert_eq!(begin["reasoning"]["summary"], "auto");
    assert!(begin.get("previous_response_id").is_none());
    assert_eq!(
        begin["input"][0],
        json!({"role":"developer","content":instructions::AGENT})
    );
    let search = begin["tools"].as_array().unwrap().iter();
    let search = search.clone().find(|t| t["name"] == "search").unwrap();
    assert_eq!(
        (search["type"].as_str(), &search["strict"]),
        (Some("function"), &json!(false))
    );
    let revision = crate::window::file_revision(b"live unsaved");
    let edit = reply(
        &[
            (
                "denied",
                "edit",
                json!({"action":"write","path":"notes.txt","content":"wrong","expectedRevision":revision}),
            ),
            (
                "approved",
                "edit",
                json!({"action":"replace","path":"notes.txt","oldText":"unsaved","newText":"updated","expectedRevision":revision}),
            ),
        ],
        "Applying the approved edit.",
    );
    let step = model_turn(model, &edit);
    assert_eq!(step["tools"], begin["tools"]);
    let input = step["input"].as_array().unwrap();
    let first_round = assistant_row(&read)["output"].clone();
    assert_eq!(json!(input[2..5]), first_round);
    assert_eq!(input[5]["type"], "function_call_output");
    assert_eq!(input[5]["call_id"], "first");
    assert!(
        input[5]["output"]
            .as_str()
            .unwrap()
            .contains("live unsaved")
    );
    let done = model_turn(model, &reply(&[], "Updated the notes."));
    let input = done["input"].as_array().unwrap();
    assert_eq!(json!(input[..6]), json!(step["input"]));
    assert_eq!(json!(input[6..10]), assistant_row(&edit)["output"]);
    assert_eq!(
        (input[10]["call_id"].as_str(), input[11]["call_id"].as_str()),
        (Some("denied"), Some("approved"))
    );
    assert!(input[10]["output"].to_string().contains("denied this tool"));
    assert!(input[11]["output"].to_string().contains("Saved"));
}

/// A later turn replays a journaled round as it was sent: its reasoning item keeps its
/// `encrypted_content`, its call and its output stay paired by `call_id`.
#[test]
fn a_journaled_round_goes_back_unchanged_on_the_next_turn() {
    let wire = Wire::OpenAiResponses;
    let round = reply(&[("call_a", "search", json!({"path":"a"}))], "");
    let batch = wire.batch(&round, 0).unwrap().unwrap();
    let mut rows = vec![batch.assistant.clone()];
    rows.extend(wire.results(
        &batch.assistant,
        &[(batch.calls[0].clone(), json!({"ok":1}))],
    ));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut next = request(
        format!("http://{}/v1", listener.local_addr().unwrap()),
        wire,
    );
    next.messages = vec![
        Message::User("find a".into()),
        Message::ToolExchange {
            rows,
            display: Arc::default(),
        },
        Message::Assistant("Found it.".into()),
        Message::User("and now?".into()),
    ];
    let server = std::thread::spawn(move || model_turn(&listener, &reply(&[], "Next.")));
    let (tx, rx) = mpsc::channel();
    let _turn = start(next, move |r| tx.send(r).unwrap()).unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap(),
        "Next."
    );
    let input = server.join().unwrap()["input"].as_array().unwrap().clone();
    let kinds: Vec<_> = input
        .iter()
        .map(|item| item["type"].as_str().or(item["role"].as_str()).unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "developer",
            "user",
            "reasoning",
            "function_call",
            "function_call_output",
            "assistant",
            "user"
        ]
    );
    assert_eq!(input[2], assistant_row(&round)["output"][0]);
    assert_eq!(input[2]["encrypted_content"], "opaque-reasoning-blob");
    assert_eq!(input[3]["call_id"], input[4]["call_id"]);
}
