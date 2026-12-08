//! Per-attachment ordered outbound writer queue for `--pty-daemon`.
//!
//! Each attached window gets its own [`Subscriber`] with a monotonic `generation` and a single
//! dedicated writer thread. Enqueueing frames inside `SessionShared::output` is purely in-memory
//! (`< 1 us`, never blocking on socket I/O), guaranteeing:
//! 1. `TAG_READY(replay)` is strictly frame #0, followed by every subsequent `TAG_RAW_OUTPUT`
//!    without gaps, duplicates, or interleaved headers.
//! 2. `TAG_LIST` and sibling sessions never wait on a slow/paused client socket.
//! 3. Bounded per-subscriber memory (`MAX_SUBSCRIBER_BACKLOG_BYTES`) applies backpressure only
//!    to the flooded PTY reader (outside `SessionShared::output`), while `abort()` immediately
//!    disconnects old readers on `TAG_DETACH`, reattach takeover, or `TAG_KILL`.

use std::collections::VecDeque;
use std::io::Write;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use super::session::lock;

/// Maximum unread payload bytes buffered in RAM for one attached client (`4 MiB`).
const MAX_SUBSCRIBER_BACKLOG_BYTES: usize = 4 << 20;
/// Maximum time a flooded PTY waits on a completely wedged subscriber before disconnecting it.
const STALLED_CLIENT_TIMEOUT: Duration = Duration::from_secs(10);

struct QueueState {
    frames: VecDeque<Vec<u8>>,
    queued_bytes: usize,
    closing: bool,
    aborted: bool,
}

pub(super) struct Subscriber {
    pub(super) generation: u64,
    queue: Mutex<QueueState>,
    cv: Condvar,
    shutdown_sock: UnixStream,
    attached_gen: Arc<AtomicU64>,
}

pub(super) fn encode_wire_frame(tag: u8, payload: &[u8]) -> Vec<u8> {
    let len = u32::try_from(payload.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(5 + payload.len());
    out.push(tag);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

impl Subscriber {
    /// Prepares a new subscriber writer before entering the session's output lock so no syscalls
    /// (`try_clone` / `thread::spawn`) happen while holding `SessionShared::output`.
    pub(super) fn create(
        session_id: u64,
        generation: u64,
        writer_stream: UnixStream,
        attached_gen: Arc<AtomicU64>,
    ) -> std::io::Result<Arc<Self>> {
        let shutdown_sock = writer_stream.try_clone()?;
        let sub = Arc::new(Self {
            generation,
            queue: Mutex::new(QueueState {
                frames: VecDeque::with_capacity(16),
                queued_bytes: 0,
                closing: false,
                aborted: false,
            }),
            cv: Condvar::new(),
            shutdown_sock,
            attached_gen,
        });
        let sub_bg = Arc::clone(&sub);
        std::thread::Builder::new()
            .name(format!("pty-daemon-out-{session_id}"))
            .spawn(move || sub_bg.writer_loop(writer_stream))?;
        Ok(sub)
    }

    /// Appends a pre-encoded wire frame in memory without blocking. Returns `(accepted, over_cap)`.
    pub(super) fn enqueue_raw_frame(&self, frame: Vec<u8>) -> (bool, bool) {
        let mut q = lock(&self.queue);
        if q.closing || q.aborted {
            return (false, false);
        }
        q.queued_bytes = q.queued_bytes.saturating_add(frame.len());
        let over_cap = q.queued_bytes > MAX_SUBSCRIBER_BACKLOG_BYTES;
        q.frames.push_back(frame);
        self.cv.notify_all();
        (true, over_cap)
    }

    /// Enqueues `(tag, payload)` in memory without blocking. Returns `(accepted, over_cap)`.
    pub(super) fn enqueue(&self, tag: u8, payload: &[u8]) -> (bool, bool) {
        self.enqueue_raw_frame(encode_wire_frame(tag, payload))
    }

    /// Waits outside `SessionShared::output` when this subscriber's backlog exceeds
    /// [`MAX_SUBSCRIBER_BACKLOG_BYTES`]. Unblocks immediately on drain, detach, takeover, or kill.
    pub(super) fn wait_for_capacity(&self) {
        let mut q = lock(&self.queue);
        let deadline = std::time::Instant::now() + STALLED_CLIENT_TIMEOUT;
        while !q.aborted && !q.closing && q.queued_bytes > MAX_SUBSCRIBER_BACKLOG_BYTES {
            let now = std::time::Instant::now();
            if now >= deadline {
                drop(q);
                self.abort();
                return;
            }
            let wait = deadline.saturating_duration_since(now);
            q = self
                .cv
                .wait_timeout(q, wait)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }

    /// Marks the queue finished so the writer flushes all queued frames (including `TAG_EXITED`)
    /// and then closes cleanly.
    pub(super) fn finish_after_drain(&self) {
        let mut q = lock(&self.queue);
        q.closing = true;
        self.cv.notify_all();
    }

    /// Immediately terminates this attachment, drops unsent frames, wakes any paced PTY reader,
    /// and shuts down both directions of the client socket so retained readers get instant EOF.
    pub(super) fn abort(&self) {
        {
            let mut q = lock(&self.queue);
            q.aborted = true;
            q.closing = true;
            q.frames.clear();
            q.queued_bytes = 0;
        }
        let _ = self.attached_gen.compare_exchange(
            self.generation,
            0,
            Ordering::AcqRel,
            Ordering::Relaxed,
        );
        self.cv.notify_all();
        let _ = self.shutdown_sock.shutdown(Shutdown::Both);
    }

    fn writer_loop(&self, mut stream: UnixStream) {
        loop {
            let next_frame = {
                let mut q = lock(&self.queue);
                while q.frames.is_empty() && !q.closing && !q.aborted {
                    q = self
                        .cv
                        .wait(q)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
                if q.aborted {
                    None
                } else if let Some(frame) = q.frames.pop_front() {
                    let was_over = q.queued_bytes > MAX_SUBSCRIBER_BACKLOG_BYTES;
                    q.queued_bytes = q.queued_bytes.saturating_sub(frame.len());
                    if was_over && q.queued_bytes <= MAX_SUBSCRIBER_BACKLOG_BYTES {
                        self.cv.notify_all();
                    }
                    Some(frame)
                } else {
                    None
                }
            };

            let Some(frame) = next_frame else {
                break;
            };
            if stream.write_all(&frame).is_err() {
                self.abort();
                return;
            }
        }
        let _ = stream.flush();
        let _ = self.attached_gen.compare_exchange(
            self.generation,
            0,
            Ordering::AcqRel,
            Ordering::Relaxed,
        );
        let _ = stream.shutdown(Shutdown::Write);
    }
}
