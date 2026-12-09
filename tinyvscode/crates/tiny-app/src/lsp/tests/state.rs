//! The pop-up state without a window: stale answers, and what typing asks for.

use std::sync::{Arc, Mutex};

use tiny_core::lsp::{Capabilities, Completion, Completions, Hover, Signatures};

use crate::lsp::{Answer, Ask, Asked, Request, Sink, State};
use tiny_ui::design;

fn attached(capabilities: Capabilities) -> (State, Arc<Mutex<Vec<Request>>>) {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let sent = Arc::clone(&sent);
        Arc::new(move |request: Request| sent.lock().unwrap().push(request)) as Sink
    };
    let mut state = State::default();
    state.attach(Arc::new(capabilities), Arc::default(), sink);
    (state, sent)
}

fn rust_like() -> Capabilities {
    Capabilities {
        hover: true,
        definition: true,
        completion: Some(tiny_core::lsp::CompletionOptions {
            trigger_characters: vec![".".into(), ":".into()],
            resolve: true,
        }),
        signature_help: Some(tiny_core::lsp::SignatureOptions {
            trigger_characters: vec!["(".into(), ",".into()],
            retrigger_characters: Vec::new(),
        }),
        text_sync: tiny_core::lsp::TextSync::default(),
        ..Capabilities::default()
    }
}

#[test]
fn an_answer_to_a_stale_request_is_dropped() {
    let (mut state, _) = attached(rust_like());
    state.open_hover("let x = 1;", 4, 4..5, false, false);
    let first = state.waiting.hover.unwrap();
    state.open_hover("let x = 1;", 8, 8..9, false, false);
    let second = state.waiting.hover.unwrap();
    assert!(second > first);
    let hover = |text: &str| {
        Answer::Hover(Some(Hover {
            markdown: text.to_owned(),
            range: None,
        }))
    };
    state.answer(first, hover("old"));
    assert_eq!(
        state.hover.as_ref().unwrap().markdown,
        None,
        "an earlier word's answer never shows"
    );
    state.answer(second, hover("new"));
    assert_eq!(
        state
            .hover
            .as_ref()
            .unwrap()
            .markdown
            .as_ref()
            .map(|(seq, text)| (*seq, text.as_str())),
        Some((second, "new"))
    );

    // An edit after a suggestion request makes its answer stale.
    state.edited("ab", Some(2), "b", 0.0);
    let due = state.suggest.as_ref().map(|suggest| suggest.due);
    assert_eq!(due, Some(design::SUGGEST_DELAY.as_secs_f64()));
    state.suggest = None;
    state.waiting.completion = Some(Asked {
        seq: 9,
        at: 2,
        start: 0,
        prefix: "ab".into(),
    });
    state.edited("abc", Some(3), "c", 1.0);
    state.answer(
        9,
        Answer::Completion(Completions {
            incomplete: false,
            items: vec![Completion::new("abcd")],
        }),
    );
    assert!(
        state.list.is_none(),
        "an answer for the text before an edit is dropped"
    );
    // A current one opens the list, ranked for the prefix asked with.
    state.waiting.completion = Some(Asked {
        seq: 10,
        at: 3,
        start: 0,
        prefix: "abc".into(),
    });
    state.answer(
        10,
        Answer::Completion(Completions {
            incomplete: false,
            items: vec![Completion::new("xyz"), Completion::new("abcd")],
        }),
    );
    let list = state.list.as_ref().unwrap();
    assert_eq!(list.shown, [1]);
}

#[test]
fn typing_triggers_suggestions_and_signature_help_as_the_server_says() {
    let (mut state, _) = attached(rust_like());
    // A trigger character asks at once, with it.
    state.edited("x.", Some(2), ".", 5.0);
    let suggest = state.suggest.as_ref().unwrap();
    assert_eq!((suggest.due, suggest.trigger.as_deref()), (5.0, Some(".")));
    // A digit starts no word; a space asks nothing.
    state.edited("x 1", Some(3), "1", 5.0);
    assert!(state.suggest.is_none());
    state.edited("x ", Some(2), " ", 5.0);
    assert!(state.suggest.is_none());
    // `(` asks for signature help; `)` closes it.
    state.edited("f(", Some(2), "(", 5.0);
    assert!(state.waiting.signature.is_some());
    assert!(matches!(
        state.outbox.last().map(|request| &request.ask),
        Some(Ask::Signature { at: 2, trigger: Some(t) }) if t == "("
    ));
    let seq = state.waiting.signature.unwrap();
    let help = Signatures {
        signatures: vec![tiny_core::lsp::Signature {
            label: "fn f(a: u8, b: u8)".into(),
            documentation: None,
            parameters: vec![5..10, 12..17],
        }],
        active_signature: 0,
        active_parameter: Some(1),
    };
    state.answer(seq, Answer::Signature(Some(help)));
    assert!(state.signature.is_some());
    state.edited("f(1)", Some(4), ")", 5.0);
    assert!(state.signature.is_none());
    // A server without suggestions is never asked for them.
    let (mut plain, _) = attached(Capabilities {
        hover: true,
        ..Capabilities::default()
    });
    plain.edited("ab", Some(2), "b", 0.0);
    plain.trigger_suggest();
    assert!(plain.suggest.is_none() && plain.outbox.is_empty());
}
