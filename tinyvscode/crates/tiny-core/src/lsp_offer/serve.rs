//! The worker thread's side: each request goes to the server without waiting, and the
//! answer comes back from the server's reader thread.

use std::collections::HashMap;
use std::io::{BufRead, Read};
use std::path::Path;

use tiny_lsp::{Location, NavTarget, Position, Range, RequestId, Server, position_of};

use super::message::{Answer, Ask, Request};

/// Lines of a definition shown in a Cmd+hover preview box.
pub const PREVIEW_LINES: usize = 12;

/// The kinds of request a worker keeps one of at a time: a newer one cancels the older.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Kind {
    Semantic(std::path::PathBuf),
    Hover,
    Preview,
    GoTo,
    Completion,
    Resolve,
    Signature,
    References,
    Navigate(NavTarget),
    InlayHints,
    Rename,
    CodeAction,
    DocumentSymbols,
    Format,
}

fn kind_of(ask: &Ask, path: &Path) -> Kind {
    match ask {
        Ask::Semantic { .. } => Kind::Semantic(path.to_owned()),
        Ask::Hover { .. } => Kind::Hover,
        Ask::Preview { .. } => Kind::Preview,
        Ask::GoTo { .. } => Kind::GoTo,
        Ask::Completion { .. } => Kind::Completion,
        Ask::Resolve(_) => Kind::Resolve,
        Ask::Signature { .. } => Kind::Signature,
        Ask::References { .. } => Kind::References,
        Ask::Navigate { target, .. } => Kind::Navigate(*target),
        Ask::InlayHints { .. } => Kind::InlayHints,
        Ask::Rename { .. } => Kind::Rename,
        Ask::CodeAction { .. } => Kind::CodeAction,
        Ask::DocumentSymbols => Kind::DocumentSymbols,
        Ask::Format { .. } => Kind::Format,
    }
}

/// Asks the server `request` on the worker thread of `path`'s server, whose text the caller
/// has already sent. The answer goes to `reply` from the server's reader thread; a request of
/// the same kind still waiting is cancelled first, so at most one per kind waits and the
/// worker never waits for an answer.
pub fn serve<S: std::hash::BuildHasher>(
    server: &mut Server,
    path: &Path,
    request: Request,
    outstanding: &mut HashMap<Kind, RequestId, S>,
    reply: impl FnOnce(u64, Answer) + Send + 'static,
) -> anyhow::Result<()> {
    let Request {
        seq,
        text,
        resolved,
        ask,
    } = request;
    let kind = kind_of(&ask, path);
    if let Some(older) = outstanding.remove(&kind) {
        server.cancel(older)?;
    }
    let position = |at: usize| resolved.map_or_else(|| position_of(&text, at), |(p, _)| p);
    let range_of = |start: usize, end: usize| match resolved {
        Some((s, Some(e))) => Range { start: s, end: e },
        _ => Range {
            start: position_of(&text, start),
            end: position_of(&text, end),
        },
    };
    let id = match ask {
        Ask::Semantic {
            start_line,
            end_line,
        } => server.semantic_tokens(path, (start_line, end_line), move |answer| {
            reply(seq, Answer::Semantic(answer.unwrap_or_default()));
        })?,
        Ask::GoTo { at } => server.definition_with(path, position(at), move |found| {
            reply(seq, Answer::GoTo(found));
        })?,
        // The preview's lines come from the text asked about in memory; a cross-file target
        // is read off the reader thread so slow disk I/O never stalls incoming LSP messages.
        Ask::Preview { at } => serve_preview(server, path, position(at), seq, text, reply)?,
        Ask::Hover { at } => server.hover(path, position(at), move |answer| {
            reply(seq, Answer::Hover(answer.ok().flatten()));
        })?,
        Ask::Completion { at, trigger } => {
            server.completion(path, position(at), trigger.as_deref(), move |answer| {
                reply(seq, Answer::Completion(answer.unwrap_or_default()));
            })?
        }
        // Every error answer (a server still indexing, a stopped one) is silent.
        Ask::Resolve(item) => server.resolve_completion(&item, move |answer| {
            reply(seq, Answer::Resolved(answer.ok()));
        })?,
        Ask::Signature { at, trigger } => {
            server.signature_help(path, position(at), trigger.as_deref(), move |answer| {
                reply(seq, Answer::Signature(answer.ok().flatten()));
            })?
        }
        Ask::References { at } => server.references(path, position(at), move |answer| {
            reply(seq, Answer::References(answer.unwrap_or_default()));
        })?,
        Ask::Navigate { target, at } => {
            server.navigate(target, path, position(at), move |answer| {
                reply(
                    seq,
                    Answer::Locations {
                        target,
                        locations: answer.unwrap_or_default(),
                    },
                );
            })?
        }
        Ask::InlayHints {
            start_line,
            end_line,
        } => serve_inlays(server, path, (start_line, end_line), seq, reply)?,
        Ask::Rename { at, new_name } => {
            server.rename(path, position(at), &new_name, move |answer| {
                reply(seq, Answer::Rename(answer));
            })?
        }
        Ask::CodeAction { start, end } => {
            let range = range_of(start, end);
            server.code_actions(path, range, move |answer| {
                reply(seq, Answer::CodeAction(answer.unwrap_or_default()));
            })?
        }
        Ask::DocumentSymbols => server.document_symbols(path, move |answer| {
            reply(seq, Answer::DocumentSymbols(answer.unwrap_or_default()));
        })?,
        Ask::Format { range, options } => {
            let on = move |answer| reply(seq, Answer::Format(answer));
            match range {
                None => server.formatting(path, options, on)?,
                Some((start, end)) => {
                    let range = range_of(start, end);
                    server.range_formatting(path, range, options, on)?
                }
            }
        }
    };
    outstanding.insert(kind, id);
    Ok(())
}

fn serve_preview(
    server: &mut Server,
    path: &Path,
    at: Position,
    seq: u64,
    text: std::sync::Arc<str>,
    reply: impl FnOnce(u64, Answer) + Send + 'static,
) -> anyhow::Result<RequestId> {
    let asked_path = path.to_owned();
    server.definition_with(path, at, move |found| {
        let Some(location) = found.ok().flatten() else {
            reply(seq, Answer::Preview(None));
            return;
        };
        if location.path == asked_path {
            reply(seq, Answer::Preview(preview(&asked_path, &text, &location)));
        } else {
            std::thread::spawn(move || {
                reply(seq, Answer::Preview(preview(&asked_path, "", &location)));
            });
        }
    })
}

fn serve_inlays(
    server: &mut Server,
    path: &Path,
    (start_line, end_line): (u32, u32),
    seq: u64,
    reply: impl FnOnce(u64, Answer) + Send + 'static,
) -> anyhow::Result<RequestId> {
    let range = Range {
        start: Position {
            line: start_line,
            character: 0,
        },
        end: Position {
            line: end_line,
            character: u32::MAX,
        },
    };
    server.inlay_hints(path, range, move |answer| {
        reply(seq, Answer::InlayHints(answer.unwrap_or_default()));
    })
}

/// The most bytes read from a file for a definition preview, so a huge one-line file cannot
/// stall the worker.
const PREVIEW_READ_LIMIT: u64 = 8 << 20;

/// Markdown for the first [`PREVIEW_LINES`] lines of a definition: from `text` when
/// it is in the file asked about, else read from disk.
fn preview(path: &Path, text: &str, location: &Location) -> Option<String> {
    let first = location.line.saturating_sub(1) as usize;
    let lines: Vec<String> = if location.path == path {
        text.lines()
            .skip(first)
            .take(PREVIEW_LINES)
            .map(str::to_owned)
            .collect()
    } else {
        let file = std::fs::File::open(&location.path).ok()?;
        std::io::BufReader::new(file.take(PREVIEW_READ_LIMIT))
            .split(b'\n')
            .skip(first)
            .take(PREVIEW_LINES)
            .map(|line| line.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
            .collect::<std::io::Result<_>>()
            .ok()?
    };
    if lines.iter().all(|line| line.trim().is_empty()) {
        return None;
    }
    let name = location
        .path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let tag = location
        .path
        .extension()
        .map_or_else(String::new, |extension| {
            extension.to_string_lossy().into_owned()
        });
    Some(format!(
        "{}\n\n{}",
        fenced("", &format!("{name}:{}", location.line)),
        fenced(&tag, &dedent(&lines))
    ))
}

/// Lines without the indentation they all share, joined.
fn dedent(lines: &[String]) -> String {
    let indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|line| line.get(indent..).unwrap_or(line.trim_start()).trim_end())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A fenced code block that no backtick run in `code` can close early.
pub fn fenced(tag: &str, code: &str) -> String {
    let mut longest = 0usize;
    let mut run = 0usize;
    for c in code.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{tag}\n{}\n{fence}", code.trim_end_matches('\n'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_takes_the_definition_lines_without_their_shared_indent() {
        let path = Path::new("/r/src/lib.rs");
        let text = "mod a {\n    pub fn f() {\n        1\n    }\n";
        let location = Location {
            path: path.to_owned(),
            line: 2,
            column: 5,
        };
        let markdown = preview(path, text, &location).unwrap();
        assert_eq!(
            markdown,
            "```\nlib.rs:2\n```\n\n```rs\npub fn f() {\n    1\n}\n```"
        );
        // Another file is read from disk, at most the preview's lines.
        let dir = tempfile::TempDir::new().unwrap();
        let other = dir.path().join("b.go");
        let long = (1..=40).fold(String::new(), |mut text, n| {
            use std::fmt::Write as _;
            let _ = writeln!(text, "line{n}");
            text
        });
        std::fs::write(&other, long).unwrap();
        let location = Location {
            path: other,
            line: 3,
            column: 1,
        };
        let markdown = preview(path, text, &location).unwrap();
        assert!(markdown.contains("```go\nline3\n"));
        assert!(markdown.contains(&format!("line{}\n```", 2 + PREVIEW_LINES)));
        assert!(!markdown.contains(&format!("line{}", 3 + PREVIEW_LINES)));
        assert_eq!(fenced("", "a ``` b"), "````\na ``` b\n````");
    }
}
