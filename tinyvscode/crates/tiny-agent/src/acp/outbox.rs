//! Lines on their way to the agent's stdin, written by a thread of their own.
//!
//! A write to a pipe blocks when the other end stops reading. The client's state is behind
//! one mutex that the window's thread takes to send a prompt or a cancel, so a write made
//! while holding it would freeze the window for as long as the agent sat still. Here a send
//! only queues the line; the thread that owns the pipe is the one that may wait.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};

use serde_json::Value;

use crate::rpc;

/// The most bytes that may wait for an agent that is not reading. Past it a send is refused,
/// as it is once the agent is gone: memory stays bounded whatever the agent does.
pub(super) const MAX_QUEUED_BYTES: usize = 64 << 20;

pub(super) struct Outbox {
    lines: Sender<String>,
    queued: Arc<AtomicUsize>,
}

impl Outbox {
    /// Starts the thread that writes to `writer`, the agent's stdin. It ends, closing the
    /// pipe, when the outbox is dropped or a write fails.
    pub(super) fn start(mut writer: impl Write + Send + 'static) -> Self {
        let (lines, waiting) = channel::<String>();
        let queued = Arc::new(AtomicUsize::new(0));
        let written = Arc::clone(&queued);
        let _ = std::thread::Builder::new()
            .name("acp-stdin".into())
            .spawn(move || {
                for line in waiting {
                    let sent = rpc::write_raw_line(&mut writer, &line);
                    written.fetch_sub(line.len(), Ordering::AcqRel);
                    if sent.is_err() {
                        break;
                    }
                }
            });
        Self { lines, queued }
    }

    /// Queues `message` and returns at once. `false` when the agent is gone, or has stopped
    /// reading with [`MAX_QUEUED_BYTES`] already waiting.
    pub(super) fn send(&self, message: &Value) -> bool {
        let Ok(line) = serde_json::to_string(message) else {
            return false;
        };
        let size = line.len();
        if self.queued.load(Ordering::Acquire).saturating_add(size) > MAX_QUEUED_BYTES {
            return false;
        }
        self.queued.fetch_add(size, Ordering::AcqRel);
        let sent = self.lines.send(line).is_ok();
        if !sent {
            self.queued.fetch_sub(size, Ordering::AcqRel);
        }
        sent
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};
    use std::time::{Duration, Instant};

    use serde_json::json;

    use super::*;

    /// An agent that reads nothing until it is told to: every write waits on `go`.
    struct Stalled {
        go: Receiver<()>,
        seen: Sender<usize>,
    }

    impl Write for Stalled {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.go
                .recv()
                .map_err(|_| std::io::Error::other("the agent is gone"))?;
            let _ = self.seen.send(bytes.len());
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// The window once froze here: the write waited on the agent while the client's lock
    /// was held. A send now returns at once however long the agent takes to read.
    #[test]
    fn a_send_returns_at_once_while_the_agent_reads_nothing() {
        let (release, go) = channel();
        let (seen, written) = channel();
        let outbox = Outbox::start(Stalled { go, seen });
        let started = Instant::now();
        for n in 0..200 {
            assert!(outbox.send(&json!({ "id": n, "text": "x".repeat(4096) })));
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "sends must not wait"
        );
        assert!(written.try_recv().is_err(), "nothing was read yet");
        // The agent reads again: what was queued arrives, in order.
        release.send(()).unwrap();
        assert!(written.recv_timeout(Duration::from_secs(5)).unwrap() > 4096);
    }

    #[test]
    fn a_full_queue_and_a_gone_agent_refuse_the_send() {
        let (release, go) = channel::<()>();
        let (seen, _written) = channel();
        let outbox = Outbox::start(Stalled { go, seen });
        // One line of half the cap fits twice at most: the third is refused.
        let half = json!("x".repeat(MAX_QUEUED_BYTES / 2));
        assert!(outbox.send(&half));
        let refused = (0..3)
            .map(|_| outbox.send(&half))
            .filter(|sent| !sent)
            .count();
        assert!(refused >= 2, "the cap holds while the agent reads nothing");
        // The agent goes away: its pipe fails, the thread ends, and sends are refused.
        drop(release);
        let deadline = Instant::now() + Duration::from_secs(5);
        while outbox.send(&json!("ping")) {
            assert!(
                Instant::now() < deadline,
                "the outbox never noticed the agent left"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
