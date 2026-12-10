//! Reads a CLI's output as lines, and notices a question left on an unfinished line. A
//! headless CLI that asks "[Y/n]" (a sign-in consent, say) waits for an answer it cannot
//! get here, and a line reader would wait with it, since the question ends no line.
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc::SyncSender};

use super::{Event, output};

/// How a line that waits for a yes/no answer ends.
const ASKS: [&str; 7] = [
    "[Y/n]:", "[y/N]:", "[y/n]:", "[Y/N]:", "(y/n)", "(Y/n)", "(y/N)",
];

pub(super) enum Piece {
    Line(String),
    /// Text left on an unfinished line that asks for an answer.
    Question(String),
}

/// Hands `each` every line, and a question left waiting, in order; stops when it returns
/// `false` or the output ends.
pub(super) fn read(
    mut reader: impl Read,
    mut each: impl FnMut(Piece) -> bool,
) -> std::io::Result<()> {
    let mut pending: Vec<u8> = Vec::new();
    let mut buffer = [0_u8; 8192];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        pending.extend_from_slice(&buffer[..read]);
        while let Some(at) = pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = pending.drain(..=at).collect();
            let text = String::from_utf8_lossy(&line);
            if !each(Piece::Line(text.trim_end_matches(['\n', '\r']).to_owned())) {
                return Ok(());
            }
        }
        let rest = String::from_utf8_lossy(&pending).trim().to_owned();
        if ASKS.iter().any(|ask| rest.ends_with(ask)) {
            pending.clear();
            if !each(Piece::Question(rest)) {
                return Ok(());
            }
        }
    }
    if !pending.is_empty() {
        each(Piece::Line(String::from_utf8_lossy(&pending).into_owned()));
    }
    Ok(())
}

/// What a reader thread shares with the run: where events go, how to wake the window, and
/// the flag that ends a turn the CLI stopped to ask about.
pub(super) type Shared = (
    SyncSender<Event>,
    Arc<dyn Fn() + Send + Sync>,
    Arc<AtomicBool>,
);

/// Reads one of the CLI's outputs on its own thread: stdout as the vendor's JSON stream
/// (`structured`), stderr as details. Returns the last line that said something: for stderr,
/// the reason a CLI that fails without a JSON error gives.
pub(super) fn spawn(
    reader: Box<dyn Read + Send>,
    structured: bool,
    (tx, wake, abandon): Shared,
    executable: &'static str,
) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut decoder = output::Decoder::default();
        let mut last = String::new();
        let send = |events: Vec<Event>| {
            for event in events {
                if tx.send(event).is_err() {
                    return false;
                }
                wake();
            }
            true
        };
        let read = read(reader, |piece| match piece {
            Piece::Line(line) => {
                if !line.trim().is_empty() {
                    line.trim().clone_into(&mut last);
                }
                send(if structured {
                    decoder.line(&line)
                } else {
                    vec![Event::Detail(line)]
                })
            }
            Piece::Question(question) => {
                abandon.store(true, Ordering::Release);
                send(vec![Event::Error(format!(
                    "The CLI stopped to ask “{question}” and cannot be answered here. Run \
                     `{executable}` once in a terminal to answer it (often a sign-in), then send \
                     again."
                ))]);
                false
            }
        });
        if let Err(error) = read {
            send(vec![Event::Error(error.to_string())]);
        }
        last
    })
}
