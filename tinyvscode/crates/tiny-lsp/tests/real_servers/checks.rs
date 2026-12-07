//! The checks every server must pass, on one language's scratch file.

use std::path::Path;
use std::sync::mpsc::{TryRecvError, channel};

use tiny_lsp::{
    Capabilities, ChangeKind, Diagnostic, Hover, Insert, Position, char_index_of, position_of,
    utf16_column,
};

use crate::support::{Session, answer, diagnostics_until, index_of, until};

/// One language's scratch source and the places the checks ask about.
pub(crate) struct Case<'a> {
    pub(crate) language: &'a str,
    /// The file's text: valid except for one type error.
    pub(crate) base: &'a str,
    /// Appended to `base` for the completion check; it ends where completion is asked.
    pub(crate) completing: &'a str,
    /// What completion must offer there.
    pub(crate) completion_label: &'a str,
    /// Appended to `base` for signature help; it ends where help is asked.
    pub(crate) signing: &'a str,
    /// The label of the parameter that must be active.
    pub(crate) active_parameter: &'a str,
    /// (needle, offset) of the hovered symbol and what the hover must mention.
    pub(crate) hover_at: (&'a str, usize),
    pub(crate) hover_fence: &'a str,
    pub(crate) hover_mentions: &'a str,
    /// (needle, offset) of a call whose definition is looked up, and the defining line's needle.
    pub(crate) definition_at: (&'a str, usize),
    pub(crate) defined_at: &'a str,
    /// The text whose span the type error must cover.
    pub(crate) wrong: &'a str,
}

pub(crate) fn check(session: &mut Session, root: &Path, file_name: &str, case: &Case) {
    let file = root.join(file_name);
    let text = case.base;
    std::fs::write(&file, text).unwrap();
    session.server().open(&file, case.language, text).unwrap();
    let capabilities = session.server().capabilities().clone();
    assert!(
        capabilities.hover && capabilities.definition,
        "{capabilities:?}"
    );
    // Both servers ask for incremental changes: every edit below goes as one range edit,
    // so a completion or signature at the edited line proves the server's text matches.
    assert_eq!(capabilities.text_sync.change, ChangeKind::Incremental);

    let (hover_at, hover) = check_hover(session, &file, case);
    check_definition(session, &file, case);
    check_diagnostics(session, &file, case);
    check_cancel(session, &file, hover_at, &hover);
    check_completion(session, &file, case, &capabilities);
    check_signature_help(session, &file, case);

    assert!(!session.server().has_exited());
    session.server().close(&file).unwrap();
}

/// Hover answers Markdown with the language's fence, once the server is ready; returns
/// where it asked and the answer.
fn check_hover(session: &mut Session, file: &Path, case: &Case) -> (Position, Hover) {
    let text = case.base;
    // Hover: Markdown with the language's fence, once the server is ready.
    let hover_at = position_of(text, index_of(text, case.hover_at.0, case.hover_at.1));
    let (hover, waited) = until("hover", || {
        let server = session.server();
        answer(|sent| {
            server.hover(file, hover_at, move |answer| {
                let _ = sent.send(answer);
            })
        })
        .and_then(|answer| answer.ok().flatten())
        .filter(|hover| hover.markdown.contains(case.hover_mentions))
    });
    eprintln!("hover ready after {waited:?}:\n{}", hover.markdown);
    assert!(
        hover.markdown.contains(&format!("```{}", case.hover_fence)),
        "{}",
        hover.markdown
    );
    if let Some(range) = hover.range {
        let start = char_index_of(text, range.start);
        assert!(start <= index_of(text, case.hover_at.0, case.hover_at.1));
    }
    (hover_at, hover)
}

/// Definition at a 1-based line and UTF-16 column finds the defining line.
fn check_definition(session: &mut Session, file: &Path, case: &Case) {
    let text = case.base;
    // Definition, at a 1-based line and UTF-16 column.
    let call = index_of(text, case.definition_at.0, case.definition_at.1);
    let at = position_of(text, call);
    let line_text = text.lines().nth(at.line as usize).unwrap();
    let column_chars = call - index_of(text, line_text, 0);
    let column = utf16_column(line_text, column_chars);
    assert_eq!(column, at.character + 1);
    let (location, _) = until("definition", || {
        session
            .server()
            .definition(file, at.line + 1, column)
            .ok()
            .flatten()
    });
    let defined = position_of(text, index_of(text, case.defined_at, 0));
    assert_eq!(location.path, file);
    assert_eq!(location.line, defined.line + 1, "{location:?}");
}

/// The type error's range covers exactly the wrong value.
fn check_diagnostics(session: &mut Session, file: &Path, case: &Case) {
    let text = case.base;
    // The type error's range covers exactly the wrong value, in UTF-16 columns.
    let wrong_start = position_of(text, index_of(text, case.wrong, 0));
    let wrong_end = position_of(text, index_of(text, case.wrong, case.wrong.chars().count()));
    let covers = |d: &Diagnostic| {
        (d.line, d.column, d.end_line, d.end_column)
            == (
                wrong_start.line + 1,
                wrong_start.character + 1,
                wrong_end.line + 1,
                wrong_end.character + 1,
            )
    };
    let problems = diagnostics_until(&session.reports, file, |list| list.iter().any(covers));
    eprintln!("diagnostics: {problems:#?}");
}

/// A cancelled request's callback never runs, and the next request still works.
fn check_cancel(session: &mut Session, file: &Path, hover_at: Position, hover: &Hover) {
    // Cancel a request in flight: its callback never runs, and the next request still works.
    let (cancelled_sent, cancelled) = channel();
    let id = session
        .server()
        .completion(file, hover_at, None, move |answer| {
            let _ = cancelled_sent.send(answer.is_ok());
        })
        .unwrap();
    session.server().cancel(id).unwrap();
    assert!(matches!(
        cancelled.try_recv(),
        Err(TryRecvError::Disconnected)
    ));
    let again = {
        let server = session.server();
        answer(|sent| {
            server.hover(file, hover_at, move |answer| {
                let _ = sent.send(answer);
            })
        })
    };
    let again = again.expect("hover after a cancel answers").unwrap();
    assert_eq!(
        again.map(|hover| hover.markdown),
        Some(hover.markdown.clone())
    );
}

/// Completion where a name is half typed offers it, replacing the typed part; resolve
/// answers when the server offers it.
fn check_completion(session: &mut Session, file: &Path, case: &Case, capabilities: &Capabilities) {
    let text = case.base;
    // Completion where a name is half typed.
    let completing = format!("{text}{}", case.completing);
    session.server().change(file, &completing).unwrap();
    let caret = completing.chars().count();
    let (item, waited) = until("completion", || {
        let server = session.server();
        let list = answer(|sent| {
            server.completion(file, position_of(&completing, caret), None, move |answer| {
                let _ = sent.send(answer);
            })
        })?
        .ok()?;
        list.items
            .into_iter()
            .find(|item| item.label == case.completion_label)
    });
    eprintln!(
        "completion ready after {waited:?}: {:?} {:?} detail {:?}",
        item.label, item.insert, item.detail
    );
    // The edit (if the server chose its range) replaces the half-typed word.
    let typed = case.completion_label.chars().count();
    match &item.insert {
        Insert::Edit(edit) => {
            assert_eq!(edit.new_text, case.completion_label);
            let start = char_index_of(&completing, edit.range.start);
            let end = char_index_of(&completing, edit.range.end);
            assert_eq!(end, caret, "{edit:?}");
            let half: String = completing.chars().skip(start).take(end - start).collect();
            assert!(
                case.completion_label.starts_with(&half) && half.chars().count() < typed,
                "the edit replaces {half:?}"
            );
        }
        Insert::Text(text) => assert_eq!(text, case.completion_label),
    }
    assert_eq!(item.caret, None, "no snippet arrives when snippets are off");
    if capabilities
        .completion
        .as_ref()
        .is_some_and(|options| options.resolve)
    {
        let resolved = {
            let server = session.server();
            answer(|sent| {
                server.resolve_completion(&item, move |answer| {
                    let _ = sent.send(answer);
                })
            })
        };
        let resolved = resolved.expect("resolve answers").unwrap();
        assert_eq!(resolved.label, item.label);
        eprintln!(
            "resolved: detail {:?}, {} characters of documentation, {} extra edits",
            resolved.detail,
            resolved.documentation.as_deref().map_or(0, str::len),
            resolved.additional_edits.len()
        );
    } else {
        eprintln!("the server does not resolve completion items");
    }
}

/// Signature help inside an unfinished call marks its second parameter.
fn check_signature_help(session: &mut Session, file: &Path, case: &Case) {
    let text = case.base;
    // Signature help inside an unfinished call, at its second argument.
    let signing = format!("{text}{}", case.signing);
    session.server().change(file, &signing).unwrap();
    let caret = signing.chars().count();
    let (help, _) = until("signature help", || {
        let server = session.server();
        answer(|sent| {
            server.signature_help(
                file,
                position_of(&signing, caret),
                Some(","),
                move |answer| {
                    let _ = sent.send(answer);
                },
            )
        })?
        .ok()
        .flatten()
    });
    eprintln!("signature help: {help:#?}");
    assert_eq!(help.active_parameter, Some(1), "{help:?}");
    let signature = &help.signatures[help.active_signature];
    let label: Vec<char> = signature.label.chars().collect();
    let active: String = label[signature.parameters[1].clone()].iter().collect();
    assert_eq!(active, case.active_parameter, "{signature:?}");
}
