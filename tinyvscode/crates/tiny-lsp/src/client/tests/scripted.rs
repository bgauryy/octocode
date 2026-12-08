//! The protocol against [`super::SERVER`]: diagnostics, definition, hover, completion,
//! resolve, signature help, cancel, and what the client advertises and answers.

use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, TryRecvError, channel};
use std::time::Duration;

use anyhow::Result;
use serde_json::{Value, json};

use super::{SERVER, Scripted, answer_of, python, scripted, waiting};
use crate::client::reader::STOPPED;
use crate::client::requests::at_params;
use crate::client::server_requests::{METHOD_NOT_FOUND, UNSUPPORTED_REQUEST};
use crate::client::{Diagnostic, Location, OnDiagnostics, REQUEST_TIMEOUT, Server, Severity};
use crate::features::{
    Capabilities, Completion, CompletionOptions, Hover, Insert, Position, Range, SignatureOptions,
    TextSync,
};

fn at(line: u32, character: u32) -> Position {
    Position { line, character }
}

/// The Markdown of the hover at `line`, which [`SERVER`] fills with a JSON report.
fn hover_text(scripted: &mut Scripted, line: u32) -> String {
    let file = scripted.file.clone();
    answer_of(|sent| {
        scripted
            .server
            .hover(&file, at(line, 0), move |answer| {
                let _ = sent.send(answer.unwrap().unwrap().markdown);
            })
            .unwrap();
    })
}

#[test]
fn diagnostics_and_definition_from_a_scripted_server() {
    let Some(python) = python() else {
        eprintln!("skipped: no python to play the language server");
        return;
    };
    let dir = tempfile::TempDir::new().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("server.py"), SERVER).unwrap();
    let file = root.join("with space.rs");

    let (reported, reports) = channel();
    let on_diagnostics: OnDiagnostics = Box::new(move |path, _version, diagnostics| {
        let _ = reported.send((path, diagnostics));
    });
    let mut server = Server::start(&format!("{python} server.py"), &root, on_diagnostics).unwrap();
    assert!(!server.has_exited());

    server.open(&file, "rust", "fn main() {}\n").unwrap();
    assert!(server.is_open(&file));
    let (path, diagnostics) = reports.recv_timeout(REQUEST_TIMEOUT).unwrap();
    assert_eq!(path, file);
    assert_eq!(
        diagnostics,
        [
            Diagnostic {
                line: 2,
                column: 5,
                end_line: 2,
                end_column: 6,
                severity: Severity::Error,
                message: "length 13".to_owned(),
            },
            Diagnostic {
                line: 1,
                column: 1,
                end_line: 1,
                end_column: 2,
                severity: Severity::Warning,
                message: "a warning".to_owned(),
            },
        ]
    );

    // A change replaces the file's problems.
    server.change(&file, "fn main() { }\n").unwrap();
    let (_, diagnostics) = reports.recv_timeout(REQUEST_TIMEOUT).unwrap();
    assert_eq!(diagnostics[0].message, "length 14");
    assert!(server.change(&root.join("never-opened.rs"), "").is_err());

    // Without waiting: the same place through a callback.
    let (sent, answer) = channel();
    server
        .definition_with(
            &file,
            Position {
                line: 1,
                character: 2,
            },
            move |found| {
                let _ = sent.send(found.unwrap());
            },
        )
        .unwrap();
    assert_eq!(
        answer.recv_timeout(REQUEST_TIMEOUT).unwrap(),
        Some(Location {
            path: root.join("other.rs"),
            line: 3,
            column: 5,
        })
    );

    let found = server.definition(&file, 2, 3).unwrap();
    assert_eq!(
        found,
        Some(Location {
            path: root.join("other.rs"),
            line: 3,
            column: 5,
        })
    );
    assert_eq!(server.definition(&file, 1, 1).unwrap(), None);

    server.save(&file).unwrap();
    server.close(&file).unwrap();
    assert!(!server.is_open(&file));
}

#[test]
fn the_client_advertises_what_it_handles_and_reads_the_capabilities() {
    let Some(mut scripted) = scripted("advertised") else {
        return;
    };
    assert_eq!(
        scripted.server.capabilities(),
        &Capabilities {
            hover: true,
            definition: true,
            workspace_symbol: true,
            completion: Some(CompletionOptions {
                trigger_characters: vec![".".into(), ":".into()],
                resolve: true,
            }),
            signature_help: Some(SignatureOptions {
                trigger_characters: vec!["(".into(), ",".into()],
                retrigger_characters: vec![")".into()],
            }),
            // The server names no `textDocumentSync`: the client keeps its defaults.
            text_sync: TextSync::default(),
            ..Capabilities::default()
        }
    );
    // What the client advertised, echoed back as the hover text.
    let advertised: Value = serde_json::from_str(&hover_text(&mut scripted, 5)).unwrap();
    let item = &advertised["completion"]["completionItem"];
    assert_eq!(item["snippetSupport"], json!(false));
    assert_eq!(
        item["documentationFormat"],
        json!(["markdown", "plaintext"])
    );
    assert_eq!(
        item["resolveSupport"]["properties"],
        json!(["documentation", "detail", "additionalTextEdits"])
    );
    assert_eq!(
        advertised["hover"]["contentFormat"],
        json!(["markdown", "plaintext"])
    );
    let signature = &advertised["signatureHelp"];
    assert_eq!(
        signature["signatureInformation"]["parameterInformation"]["labelOffsetSupport"],
        json!(true)
    );
    assert_eq!(signature["contextSupport"], json!(true));
    assert!(advertised["definition"].is_object() && advertised["publishDiagnostics"].is_object());
}

#[test]
fn server_requests_get_the_answer_their_method_needs() {
    let Some(mut scripted) = scripted("replies") else {
        return;
    };
    // Each request the server sent got the answer its method needs; a notification with a
    // `null` id got none.
    let replies: Value = serde_json::from_str(&hover_text(&mut scripted, 6)).unwrap();
    assert_eq!(
        replies,
        json!([
            { "jsonrpc": "2.0", "id": 96, "result": {
                "applied": false, "failureReason": UNSUPPORTED_REQUEST } },
            { "jsonrpc": "2.0", "id": 98, "error": {
                "code": METHOD_NOT_FOUND, "message": "custom/unknown is not supported" } },
            { "jsonrpc": "2.0", "id": 99, "result": [null, null] },
            { "jsonrpc": "2.0", "id": "progress", "result": null },
        ])
    );
}

#[test]
fn hover_answers_markdown_or_nothing() {
    let Some(Scripted {
        mut server, file, ..
    }) = scripted("hover")
    else {
        return;
    };
    let mut hover = |line, character| {
        answer_of(|sent| {
            server
                .hover(&file, at(line, character), move |answer| {
                    let _ = sent.send(answer.unwrap());
                })
                .unwrap();
        })
    };
    assert_eq!(
        hover(1, 3),
        Some(Hover {
            markdown: "```rust\nfn f()\n```\n\n---\n\ndocs".into(),
            range: Some(Range {
                start: at(1, 2),
                end: at(1, 4)
            }),
        })
    );
    assert_eq!(hover(0, 0), None);
}

#[test]
fn completion_sends_its_context_and_resolves() {
    let Some(Scripted {
        mut server, file, ..
    }) = scripted("completion")
    else {
        return;
    };
    let context = |completion: &Completion| -> Value {
        serde_json::from_str(completion.detail.as_deref().unwrap()).unwrap()
    };
    let mut complete = |trigger: Option<&str>| {
        answer_of(|sent| {
            server
                .completion(&file, at(0, 1), trigger, move |answer| {
                    let _ = sent.send(answer.unwrap());
                })
                .unwrap();
        })
    };
    let triggered = complete(Some("."));
    let invoked = complete(None);
    assert!(triggered.incomplete);
    let push = &triggered.items[0];
    assert_eq!(
        (&push.insert, push.caret),
        (&Insert::Text("push(v)".into()), Some(5))
    );
    assert_eq!(
        context(push),
        json!({ "triggerKind": 2, "triggerCharacter": "." })
    );
    assert_eq!(context(&invoked.items[0]), json!({ "triggerKind": 1 }));
    let resolved = answer_of(|sent| {
        server
            .resolve_completion(push, move |answer| {
                let _ = sent.send(answer.unwrap());
            })
            .unwrap();
    });
    assert_eq!(resolved.documentation.as_deref(), Some("resolved 7"));
    assert_eq!(resolved.insert, push.insert);
}

#[test]
fn signature_help_sends_its_context() {
    let Some(Scripted {
        mut server, file, ..
    }) = scripted("signature")
    else {
        return;
    };
    let help = answer_of(|sent| {
        server
            .signature_help(&file, at(0, 1), Some("("), move |answer| {
                let _ = sent.send(answer.unwrap().unwrap());
            })
            .unwrap();
    });
    assert_eq!(help.active_parameter, Some(1));
    assert_eq!(help.signatures[0].parameters, [7..12, 14..21]);
    let echoed: Value =
        serde_json::from_str(help.signatures[0].documentation.as_deref().unwrap()).unwrap();
    assert_eq!(
        echoed,
        json!({ "triggerKind": 2, "triggerCharacter": "(", "isRetrigger": false })
    );
}

#[test]
fn cancel_and_a_timeout_drop_the_waiter_and_tell_the_server() {
    let Some(Scripted {
        mut server,
        file,
        reports,
        ..
    }) = scripted("cancel")
    else {
        return;
    };
    // A held request, cancelled: its callback is dropped uncalled and the server is told.
    let (held_sent, held_answer) = channel::<Result<Option<Hover>>>();
    let held = server
        .hover(&file, at(9, 0), move |answer| {
            let _ = held_sent.send(answer);
        })
        .unwrap();
    assert_eq!(waiting(&server), 1);
    server.cancel(held).unwrap();
    assert_eq!(waiting(&server), 0);
    assert!(matches!(
        held_answer.try_recv(),
        Err(TryRecvError::Disconnected)
    ));
    let (path, notice) = reports.recv_timeout(REQUEST_TIMEOUT).unwrap();
    assert_eq!(path, PathBuf::from("/cancelled"));
    assert_eq!(notice[0].message, format!("cancelled {}", held.0));
    server.cancel(held).unwrap();

    // A blocking request that times out stops waiting and tells the server.
    let timed_out = server.request_within(
        "textDocument/hover",
        at_params(&file, at(9, 0)),
        Duration::from_millis(100),
    );
    assert!(timed_out.is_err());
    assert_eq!(waiting(&server), 0, "the timed-out waiter is removed");
    let (path, notice) = reports.recv_timeout(REQUEST_TIMEOUT).unwrap();
    assert_eq!(path, PathBuf::from("/cancelled"));
    assert_eq!(notice[0].message, format!("cancelled {}", server.next_id));
}

#[test]
fn the_server_ending_tells_each_waiter_once() {
    let Some(Scripted {
        mut server, file, ..
    }) = scripted("ending")
    else {
        return;
    };
    // The server ends with two requests waiting: each callback hears it once.
    let asked: Vec<_> = [9, 8]
        .into_iter()
        .map(|line| {
            let (sent, answer) = channel();
            server
                .hover(&file, at(line, 0), move |result| {
                    let _ = sent.send(result.map(|_| ()).map_err(|err| err.to_string()));
                })
                .unwrap();
            answer
        })
        .collect();
    for answer in asked {
        assert_eq!(
            answer.recv_timeout(REQUEST_TIMEOUT).unwrap(),
            Err(STOPPED.to_owned())
        );
        assert_eq!(
            answer.recv_timeout(REQUEST_TIMEOUT),
            Err(RecvTimeoutError::Disconnected)
        );
    }
    assert_eq!(waiting(&server), 0);
    // After that, the server counts as gone and a new request fails at once.
    assert!(server.has_exited());
    assert!(server.hover(&file, at(1, 0), |_| {}).is_err());
}
