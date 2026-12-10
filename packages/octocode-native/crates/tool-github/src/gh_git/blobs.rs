//! Blob-only transfers for ghStructure `materialize`: the blobs a listing
//! already named by id, fetched in one request into a throwaway bare
//! repository and read back with `cat-file --batch`.
//!
//! No commit, tree, checkout or shared store is involved: a store holds
//! only the blobs one call asked for and is deleted when the call ends.
//!
//! Never ask git for sizes or listings of this store (`ls-tree -l`,
//! `cat-file -s`, `cat-file --batch-check`): a store that holds only some
//! objects may fetch each missing blob one request at a time to answer
//! them. Sizes and ids come from the REST tree the caller already read.
use super::endpoint::{repository_url, web_root};
use super::process::process_alive;
use super::step::{Step, run, run_with, scoped, step_timeout};
use super::{GitContext, GitError, GitSetup, control};
use octocode_contract_types::ErrorCode;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

pub mod frames;
pub use frames::Frame;
use frames::FrameParser;
#[cfg(test)]
mod tests;

/// Where throwaway stores live under the Octocode home.
const STORE_PARENT: [&str; 2] = ["tmp", "materialize-git"];

/// A bare repository that exists for one materialize call and is removed
/// when the last holder drops it (the call ending, failing or cancelled).
pub(crate) struct BlobStore {
    dir: PathBuf,
    repository_url: String,
}

impl Drop for BlobStore {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The pid a store directory name (`<pid>-<nonce>`) records.
fn owner_pid(name: &str) -> Option<u32> {
    let (pid, nonce) = name.split_once('-')?;
    let hex_nonce = nonce.len() == 32 && nonce.bytes().all(|byte| byte.is_ascii_hexdigit());
    (hex_nonce && !pid.is_empty() && pid.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| pid.parse().ok())
        .flatten()
}

/// Remove the stores of processes that no longer run (a killed call leaves
/// its store behind). A live process's store, this one's included, stays.
fn sweep_stale(parent: &Path) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let stale =
            owner_pid(&name).is_some_and(|pid| pid != std::process::id() && !process_alive(pid));
        if stale && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// `oid` per line: what `fetch --stdin` and `cat-file --batch` read.
fn oid_lines(oids: &[String]) -> Vec<u8> {
    let mut lines = Vec::with_capacity(oids.len() * 41);
    for oid in oids {
        lines.extend_from_slice(oid.as_bytes());
        lines.push(b'\n');
    }
    lines
}

impl BlobStore {
    fn create(context: &GitContext<'_>, repository_url: String) -> Result<Self, GitError> {
        let parent = STORE_PARENT
            .iter()
            .fold(context.config.home.clone(), |path, part| path.join(part));
        std::fs::create_dir_all(&parent).map_err(|error| {
            GitError::new(
                ErrorCode::GitFailed,
                format!("Failed to create the blob store directory: {error}"),
            )
        })?;
        sweep_stale(&parent);
        let mut nonce = [0_u8; 16];
        getrandom::fill(&mut nonce)
            .map_err(|error| GitError::new(ErrorCode::GitFailed, error.to_string()))?;
        // Owned before `init` runs, so a store the init half-made is removed.
        let store = Self {
            dir: parent.join(format!("{}-{}", std::process::id(), hex::encode(nonce))),
            repository_url,
        };
        run(
            context,
            vec![
                "init".into(),
                "--bare".into(),
                "--quiet".into(),
                "--".into(),
                store.dir.as_os_str().to_owned(),
            ],
            step_timeout(context),
            "initialize blob store",
            None,
        )?;
        Ok(store)
    }

    /// Fetch `oids` (blob ids the remote's tree names) in one transfer. A
    /// remote that refuses an id refuses the whole fetch.
    fn fetch(&self, context: &GitContext<'_>, oids: &[String]) -> Result<(), GitError> {
        let mut args = scoped(
            &self.dir,
            &[
                "-c",
                // Keep the received pack: unpacking it would write one loose
                // file per blob that this store reads once and drops.
                "transfer.unpackLimit=1",
                "-c",
                "gc.auto=0",
                // Git before 2.4x spawns `maintenance run --auto` after every
                // fetch and waits for it, whatever `gc.auto` says.
                "-c",
                "maintenance.auto=false",
                "fetch",
                "--no-tags",
                "--no-write-fetch-head",
                "--quiet",
                "--stdin",
                "--",
            ],
        );
        args.push(self.repository_url.clone().into());
        let input = oid_lines(oids);
        run_with(
            context,
            Step {
                args,
                timeout: step_timeout(context),
                label: "fetch blobs",
                authorization_url: Some(&self.repository_url),
                stdin: Some(&input),
            },
            None,
        )?;
        Ok(())
    }

    /// Read `oids` back, each as one [`Frame`] in the order given (`0..`). A
    /// blob longer than `limit` is reported by size and its bytes dropped as
    /// they arrive; an `on_frame` error stops reading immediately.
    fn read(
        &self,
        context: &GitContext<'_>,
        oids: &[String],
        limit: usize,
        on_frame: &mut (dyn FnMut(usize, Frame) -> Result<(), GitError> + Send),
    ) -> Result<(), GitError> {
        let input = oid_lines(oids);
        let mut parser = FrameParser::new(limit);
        let mut stopped: Option<GitError> = None;
        let mut index = 0_usize;
        let outcome = run_with(
            context,
            Step {
                // All ids are written at once and stdin then closes: nothing
                // waits on one object's output before asking the next, so
                // git flushes by buffer instead of per object.
                args: scoped(&self.dir, &["cat-file", "--batch", "--buffer"]),
                timeout: step_timeout(context),
                label: "read fetched blobs",
                authorization_url: None,
                stdin: Some(&input),
            },
            Some(&mut |chunk| parse_chunk(&mut parser, chunk, &mut index, &mut stopped, on_frame)),
        );
        if let Some(error) = stopped {
            return Err(error);
        }
        outcome?;
        parser
            .finish()
            .map_err(|message| GitError::new(ErrorCode::GitFailed, message))
    }
}

/// Feed `chunk` into `parser` one newline-bounded piece at a time so at most
/// one [`Frame`] completes per step and an `on_frame` error stops before the
/// next object header or body is parsed.
fn parse_chunk(
    parser: &mut FrameParser,
    mut rest: &[u8],
    index: &mut usize,
    stopped: &mut Option<GitError>,
    on_frame: &mut (dyn FnMut(usize, Frame) -> Result<(), GitError> + Send),
) -> Result<(), GitError> {
    if let Some(error) = stopped.clone() {
        return Err(error);
    }
    while !rest.is_empty() {
        let piece_len = memchr::memchr(b'\n', rest).map_or(rest.len(), |newline| newline + 1);
        let (piece, after) = rest.split_at(piece_len);
        rest = after;
        let parse_result = parser.push(piece, &mut |frame| {
            if stopped.is_none() {
                let current = *index;
                *index += 1;
                if let Err(error) = on_frame(current, frame) {
                    *stopped = Some(error);
                }
            }
        });
        if let Some(error) = stopped.clone() {
            return Err(error);
        }
        parse_result.map_err(|message| GitError::new(ErrorCode::GitFailed, message))?;
    }
    Ok(())
}

/// What a materialize call needs to read blobs through git: the clone
/// tool's git, limiter, credential and cancellation, and the web root of
/// the API endpoint.
pub struct BlobSource {
    setup: Arc<GitSetup>,
    root: url::Url,
}

impl BlobSource {
    /// `None` where git cannot serve the call: no persistent storage, or an
    /// endpoint with no git URL (an API proxy).
    pub fn new(setup: Arc<GitSetup>) -> Option<Self> {
        if !setup.config.persistent {
            return None;
        }
        let root = web_root(&setup.endpoint).ok()?;
        Some(Self { setup, root })
    }

    /// A throwaway store for `owner/repo`; fails when git is missing or too
    /// old, which the caller answers by reading over REST.
    pub async fn open(&self, owner: &str, repo: &str) -> Result<BlobSession, GitError> {
        let url = repository_url(&self.root, owner, repo)?;
        let store = self
            .setup
            .off_runtime(move |context| {
                context.git.assert_available(&control(context))?;
                BlobStore::create(context, url)
            })
            .await?;
        Ok(BlobSession {
            setup: Arc::clone(&self.setup),
            store: Arc::new(store),
        })
    }
}

/// One call's store: waves of blobs fetched into it. The directory goes
/// when the session and any wave still running on it are done.
pub struct BlobSession {
    setup: Arc<GitSetup>,
    store: Arc<BlobStore>,
}

enum HandoffState {
    Idle,
    Ready(usize, Frame),
    Processing,
    Ack(Result<(), GitError>),
    Closed,
}

enum PollFrame {
    Frame(usize, Frame),
    Wait,
    Done,
}

/// Lockstep single-frame handoff between the blocking `cat-file --batch`
/// reader and the async `stream_wave` caller so at most one decoded [`Frame`]
/// buffer resides in memory at any instant.
struct Handoff {
    state: Mutex<HandoffState>,
    worker_wake: Condvar,
    caller_wake: tokio::sync::Notify,
}

impl Handoff {
    fn new() -> Self {
        Self {
            state: Mutex::new(HandoffState::Idle),
            worker_wake: Condvar::new(),
            caller_wake: tokio::sync::Notify::new(),
        }
    }

    fn send(&self, context: &GitContext<'_>, index: usize, frame: Frame) -> Result<(), GitError> {
        context
            .cancellation
            .check()
            .map_err(|message| GitError::new(ErrorCode::Cancelled, message))?;
        if std::time::Instant::now() >= context.deadline {
            return Err(GitError::new(
                ErrorCode::Timeout,
                "git read fetched blobs exceeded its execution deadline",
            ));
        }
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if matches!(*state, HandoffState::Closed) {
                return Err(GitError::new(
                    ErrorCode::Cancelled,
                    "blob wave stream closed",
                ));
            }
            *state = HandoffState::Ready(index, frame);
        }
        self.caller_wake.notify_one();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            match std::mem::replace(&mut *state, HandoffState::Idle) {
                HandoffState::Ack(result) => return result,
                HandoffState::Closed => {
                    *state = HandoffState::Closed;
                    return Err(GitError::new(
                        ErrorCode::Cancelled,
                        "blob wave stream closed",
                    ));
                }
                waiting @ (HandoffState::Idle
                | HandoffState::Ready(..)
                | HandoffState::Processing) => {
                    *state = waiting;
                    state = self
                        .worker_wake
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
        }
    }

    fn poll(&self) -> PollFrame {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        match std::mem::replace(&mut *state, HandoffState::Idle) {
            HandoffState::Ready(index, frame) => {
                *state = HandoffState::Processing;
                PollFrame::Frame(index, frame)
            }
            HandoffState::Closed => {
                *state = HandoffState::Closed;
                PollFrame::Done
            }
            waiting @ (HandoffState::Idle | HandoffState::Processing | HandoffState::Ack(_)) => {
                *state = waiting;
                PollFrame::Wait
            }
        }
    }

    fn acknowledge(&self, outcome: Result<(), GitError>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !matches!(*state, HandoffState::Closed) {
            *state = HandoffState::Ack(outcome);
        }
        drop(state);
        self.worker_wake.notify_one();
    }
}

struct WorkerGuard(Arc<Handoff>);

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(PoisonError::into_inner);
        *state = HandoffState::Closed;
        drop(state);
        self.0.caller_wake.notify_one();
    }
}

struct CallerGuard(Arc<Handoff>);

impl Drop for CallerGuard {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !matches!(*state, HandoffState::Ack(Err(_))) {
            *state = HandoffState::Closed;
        }
        drop(state);
        self.0.worker_wake.notify_one();
    }
}

impl BlobSession {
    /// Fetch `oids` in one transfer and hand each decoded [`Frame`] (`0..`) to
    /// `on_frame` as it streams off `git cat-file --batch`, holding at most one
    /// single-blob frame buffer in memory at a time. A blob longer than `limit`
    /// is a [`Frame::Oversized`]; one the store lacks, a [`Frame::Missing`].
    pub async fn stream_wave<F>(
        &self,
        oids: Vec<String>,
        limit: usize,
        mut on_frame: F,
    ) -> Result<(), GitError>
    where
        F: FnMut(usize, Frame) -> Result<(), GitError> + Send,
    {
        if oids.is_empty() {
            return Ok(());
        }
        let handoff = Arc::new(Handoff::new());
        let _caller = CallerGuard(Arc::clone(&handoff));
        let worker_guard = WorkerGuard(Arc::clone(&handoff));
        let worker_handoff = Arc::clone(&handoff);
        let store = Arc::clone(&self.store);
        let worker = self.setup.off_runtime(move |context| {
            let _worker = worker_guard;
            store.fetch(context, &oids)?;
            store.read(context, &oids, limit, &mut |index, frame| {
                worker_handoff.send(context, index, frame)
            })
        });
        let consumer = async {
            loop {
                match handoff.poll() {
                    PollFrame::Frame(index, frame) => {
                        let outcome = on_frame(index, frame);
                        let failed = outcome.is_err();
                        handoff.acknowledge(outcome);
                        if failed {
                            break;
                        }
                    }
                    PollFrame::Done => break,
                    PollFrame::Wait => handoff.caller_wake.notified().await,
                }
            }
        };
        let (result, ()) = futures_util::future::join(worker, consumer).await;
        result
    }

    /// Fetch `oids` in one transfer and read each back. A blob longer than
    /// `limit` is a [`Frame::Oversized`]; one the store lacks, a
    /// [`Frame::Missing`].
    pub async fn wave(&self, oids: Vec<String>, limit: usize) -> Result<Vec<Frame>, GitError> {
        let mut frames = Vec::with_capacity(oids.len());
        self.stream_wave(oids, limit, |_, frame| {
            frames.push(frame);
            Ok(())
        })
        .await?;
        Ok(frames)
    }
}
