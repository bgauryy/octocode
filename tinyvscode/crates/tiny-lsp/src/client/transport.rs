//! The JSON-RPC framing: a `Content-Length` header block, then the JSON body; and the queue
//! and thread that write every message, so no caller waits for the server's input.

use std::io::{BufRead, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use anyhow::{Result, anyhow};
use serde_json::Value;

use super::reader::STOPPED;

/// The largest message read from a server.
pub(super) const MAX_MESSAGE_BYTES: usize = 64 << 20;
/// Bounds on a single LSP header block so a broken server cannot grow a line or header list
/// without bound.
pub(super) const MAX_HEADER_LINE_BYTES: usize = 8 << 10;
pub(super) const MAX_HEADERS: usize = 64;

/// The most bytes waiting to be written to a server before a new message is refused: a
/// server that has not read this much has stopped reading, and its queue must not grow
/// without bound. A single message is never refused for its size alone (an empty queue
/// takes any message).
pub(super) const MAX_QUEUED_BYTES: usize = MAX_MESSAGE_BYTES;

/// What `Outbox::send` says when the server stopped reading its input.
pub(super) const NOT_READING: &str = "the language server is not reading its input";

/// The queue of messages to the server's input. Sending never waits for the server: the
/// writer thread ([`write_loop`]) owns the input and writes the queue in order, so a server
/// that stops reading delays only that thread.
#[derive(Clone)]
pub(super) struct Outbox {
    bodies: Sender<Vec<u8>>,
    /// Bytes queued and not yet written.
    queued: Arc<AtomicUsize>,
}

/// The receiving end of an [`Outbox`], which its writer thread drains.
pub(super) struct Queue {
    bodies: Receiver<Vec<u8>>,
    queued: Arc<AtomicUsize>,
}

impl Outbox {
    pub(super) fn new() -> (Self, Queue) {
        let (bodies, to_write) = channel();
        let queued = Arc::new(AtomicUsize::new(0));
        let queue = Queue {
            bodies: to_write,
            queued: Arc::clone(&queued),
        };
        (Self { bodies, queued }, queue)
    }

    /// Queues a message; an error when the writer has stopped (the connection ended) or
    /// the server has left [`MAX_QUEUED_BYTES`] unread.
    pub(super) fn send(&self, message: &Value) -> Result<()> {
        let body = serde_json::to_vec(message)?;
        let size = body.len();
        self.queued
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |queued| {
                (queued == 0 || queued.saturating_add(size) <= MAX_QUEUED_BYTES)
                    .then(|| queued.saturating_add(size))
            })
            .map_err(|_| anyhow!(NOT_READING))?;
        if self.bodies.send(body).is_err() {
            self.queued.fetch_sub(size, Ordering::AcqRel);
            return Err(anyhow!(STOPPED));
        }
        Ok(())
    }
}

/// Writes one message with its header.
fn write_frame(input: &mut impl Write, body: &[u8]) -> std::io::Result<()> {
    write!(input, "Content-Length: {}\r\n\r\n", body.len())?;
    input.write_all(body)?;
    input.flush()
}

/// What one read of the server's output gave.
#[derive(Debug, PartialEq)]
pub(super) enum Frame {
    Message(Value),
    /// A whole message that is not JSON or is larger than the limit: dropped, and the next
    /// one is read.
    Skipped,
    /// The end of the stream, a read error, or headers without a length: nothing after
    /// can be framed.
    End,
}

/// Drops the rest of a header line longer than [`MAX_HEADER_LINE_BYTES`]; `false` at the end
/// of the stream.
fn skip_line(reader: &mut impl BufRead) -> bool {
    loop {
        let Ok(buffer) = reader.fill_buf() else {
            return false;
        };
        if buffer.is_empty() {
            return false;
        }
        if let Some(at) = buffer.iter().position(|&byte| byte == b'\n') {
            reader.consume(at + 1);
            return true;
        }
        let all = buffer.len();
        reader.consume(all);
    }
}

/// Reads one message: headers up to an empty line, then `Content-Length` bytes of JSON. A
/// body over `max_body` bytes is read past without being kept. Memory stays bounded: a long
/// header line is dropped, and headers past [`MAX_HEADERS`] are not looked at.
pub(super) fn read_frame(reader: &mut impl BufRead, max_body: usize) -> Frame {
    let mut length = None;
    let mut headers = 0usize;
    let mut line = Vec::new();
    loop {
        line.clear();
        let Ok(read) = reader
            .by_ref()
            .take((MAX_HEADER_LINE_BYTES + 1) as u64)
            .read_until(b'\n', &mut line)
        else {
            return Frame::End;
        };
        if read == 0 {
            return Frame::End;
        }
        if line.last() != Some(&b'\n') {
            // Longer than a header line may be, or cut off by the end of the stream.
            if !skip_line(reader) {
                return Frame::End;
            }
            continue;
        }
        let header = String::from_utf8_lossy(&line);
        let header = header.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            break;
        }
        headers += 1;
        if headers > MAX_HEADERS {
            continue;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let Some(length) = length else {
        return Frame::End;
    };
    if length > max_body {
        let dropped = std::io::copy(
            &mut reader.by_ref().take(length as u64),
            &mut std::io::sink(),
        );
        return match dropped {
            Ok(dropped) if dropped == length as u64 => Frame::Skipped,
            _ => Frame::End,
        };
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() {
        return Frame::End;
    }
    serde_json::from_slice(&body).map_or(Frame::Skipped, Frame::Message)
}

/// The writer thread: writes the queue in order. It ends when every [`Outbox`] is gone
/// (the server and the reader dropped theirs), or when a write fails; then `on_failure`
/// runs, so whoever waits learns the connection is over.
pub(super) fn write_loop(mut input: impl Write, queue: Queue, on_failure: impl FnOnce()) {
    for body in queue.bodies {
        let written = write_frame(&mut input, &body);
        queue.queued.fetch_sub(body.len(), Ordering::AcqRel);
        if written.is_err() {
            on_failure();
            return;
        }
    }
}
