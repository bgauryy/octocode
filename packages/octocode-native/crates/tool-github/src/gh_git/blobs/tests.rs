use super::frames::{Frame, FrameParser};
use super::{BlobSource, parse_chunk};
use crate::gh_git::{
    GitConfig, GitError, GitOutput, GitRunControl, GitRunRequest, GitRunner, GitSetup,
};
use octocode_contract_types::ErrorCode;
use octocode_github::{GitHubBudget, GitHubEndpoint, GitLimiter};
use octocode_runtime_base::execution::cancel::{CancellationCheck, NeverCancel};
use octocode_runtime_base::policy::path::{PathPolicy, PathPolicyConfig};
use octocode_runtime_base::test_support::Fixture;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const OID: &str = "0123456789abcdef0123456789abcdef01234567";

fn parse(limit: usize, pieces: &[&[u8]]) -> Result<Vec<Frame>, String> {
    let mut parser = FrameParser::new(limit);
    let mut frames = Vec::new();
    for piece in pieces {
        parser.push(piece, &mut |frame| frames.push(frame))?;
    }
    parser.finish()?;
    Ok(frames)
}

fn blob(bytes: &[u8]) -> Frame {
    Frame::Blob {
        oid: OID.into(),
        bytes: bytes.to_vec(),
    }
}

#[test]
fn a_body_is_read_whole_whatever_the_chunk_boundaries() {
    let stream = format!("{OID} blob 11\nhello\nworld\n").into_bytes();
    let whole = parse(64, &[&stream]).unwrap();
    assert_eq!(whole, [blob(b"hello\nworld")]);
    // Every split point, including inside the header and between the body
    // and the newline that closes it.
    for at in 0..=stream.len() {
        let (head, tail) = stream.split_at(at);
        assert_eq!(parse(64, &[head, tail]).unwrap(), whole, "split at {at}");
    }
    // One byte at a time.
    let bytes: Vec<&[u8]> = stream.chunks(1).collect();
    assert_eq!(parse(64, &bytes).unwrap(), whole);
}

#[test]
fn an_empty_blob_a_missing_object_and_a_run_of_objects() {
    let stream = format!("{OID} blob 0\n\n{OID} missing\n{OID} blob 2\n\n\n").into_bytes();
    assert_eq!(
        parse(64, &[&stream]).unwrap(),
        [blob(b""), Frame::Missing { oid: OID.into() }, blob(b"\n\n")]
    );
}

#[test]
fn a_blob_past_the_limit_is_named_by_size_and_its_bytes_are_dropped() {
    let stream = format!("{OID} blob 10\n0123456789\n{OID} blob 3\nabc\n").into_bytes();
    assert_eq!(
        parse(5, &[&stream]).unwrap(),
        [
            Frame::Oversized {
                oid: OID.into(),
                size: 10
            },
            blob(b"abc")
        ]
    );
}

#[test]
fn output_that_is_cut_or_unexpected_is_a_failure_not_a_smaller_blob() {
    let cut = format!("{OID} blob 10\n01234").into_bytes();
    assert!(parse(64, &[&cut]).is_err(), "ends inside a body");
    assert!(
        parse(64, &[OID.as_bytes()]).is_err(),
        "ends inside a header"
    );
    let tree = format!("{OID} tree 1\nx\n").into_bytes();
    assert!(parse(64, &[&tree]).is_err(), "only blobs are asked for");
    let ragged = format!("{OID} blob 1\nxy").into_bytes();
    assert!(parse(64, &[&ragged]).is_err(), "a body ends in a newline");
}

struct StreamGit {
    chunks: Vec<Vec<u8>>,
    chunks_sent: Arc<AtomicUsize>,
    in_flight_frames: Arc<AtomicUsize>,
}

impl GitRunner for StreamGit {
    fn run(
        &self,
        request: &GitRunRequest<'_>,
        _control: &GitRunControl<'_>,
    ) -> Result<GitOutput, GitError> {
        let stdout = if request.label == "check Git availability" {
            "git version 2.43.0\n".to_owned()
        } else {
            String::new()
        };
        Ok(GitOutput {
            stdout,
            stderr: String::new(),
        })
    }

    fn run_nul_records(
        &self,
        _request: &GitRunRequest<'_>,
        _control: &GitRunControl<'_>,
        _record: &mut (dyn FnMut(&[u8]) -> Result<(), GitError> + Send),
    ) -> Result<GitOutput, GitError> {
        Ok(GitOutput {
            stdout: String::new(),
            stderr: String::new(),
        })
    }

    fn run_stream(
        &self,
        _request: &GitRunRequest<'_>,
        _control: &GitRunControl<'_>,
        sink: &mut (dyn FnMut(&[u8]) -> Result<(), GitError> + Send),
    ) -> Result<GitOutput, GitError> {
        for chunk in &self.chunks {
            self.chunks_sent.fetch_add(1, Ordering::SeqCst);
            sink(chunk)?;
            assert_eq!(
                self.in_flight_frames.load(Ordering::SeqCst),
                0,
                "each frame must be processed and dropped before the next chunk advances"
            );
        }
        Ok(GitOutput {
            stdout: String::new(),
            stderr: String::new(),
        })
    }
}

struct FlagCancel(Arc<AtomicBool>);

impl CancellationCheck for FlagCancel {
    fn check(&self) -> Result<(), String> {
        if self.0.load(Ordering::SeqCst) {
            Err("cancelled".into())
        } else {
            Ok(())
        }
    }
}

fn mock_source(
    home: &Path,
    git: Arc<dyn GitRunner>,
    cancellation: Arc<dyn CancellationCheck + Send>,
) -> BlobSource {
    let endpoint = GitHubEndpoint::new(url::Url::parse("https://api.github.com").expect("url"))
        .expect("endpoint");
    BlobSource::new(Arc::new(GitSetup {
        config: GitConfig::persistent(home),
        endpoint,
        git_limiter: GitLimiter::new(GitHubBudget::relaxed(), None),
        credential: None,
        cancellation,
        deadline: Instant::now() + Duration::from_secs(30),
        path_policy: PathPolicy::new(PathPolicyConfig::default()).expect("policy"),
        git,
    }))
    .expect("persistent cloud source")
}

fn oid_n(index: usize) -> String {
    format!("{index:040x}")
}

fn cat_file_blob(oid: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!("{oid} blob {}\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out.push(b'\n');
    out
}

#[tokio::test]
async fn stream_wave_delivers_frames_in_order_holding_at_most_one_frame() {
    let home = Fixture::new();
    let blob_size = 64 * 1024;
    let count = 20_usize;
    let oids: Vec<String> = (0..count).map(oid_n).collect();
    let chunks: Vec<Vec<u8>> = (0..count)
        .map(|index| match index {
            7 => format!("{} missing\n", oids[index]).into_bytes(),
            13 => cat_file_blob(&oids[index], &vec![b'z'; blob_size * 2]),
            _ => cat_file_blob(
                &oids[index],
                &vec![u8::try_from(index).unwrap_or(0); blob_size],
            ),
        })
        .collect();

    let chunks_sent = Arc::new(AtomicUsize::new(0));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let git = Arc::new(StreamGit {
        chunks: chunks.clone(),
        chunks_sent: Arc::clone(&chunks_sent),
        in_flight_frames: Arc::clone(&in_flight),
    });
    let source = mock_source(&home.0, git, Arc::new(NeverCancel));
    let session = source.open("octo", "demo").await.expect("session");

    let mut seen_indices = Vec::new();
    let mut peak_live_frames = 0_usize;
    let mut peak_live_bytes = 0_usize;
    session
        .stream_wave(oids.clone(), blob_size, |index, frame| {
            let live = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            peak_live_frames = peak_live_frames.max(live);
            // Producer has sent only chunks up to `index + 1`: later blobs were not read yet.
            assert_eq!(chunks_sent.load(Ordering::SeqCst), index + 1);
            match &frame {
                Frame::Blob { oid, bytes } => {
                    assert_eq!(oid, &oids[index]);
                    assert_eq!(bytes.len(), blob_size);
                    peak_live_bytes = peak_live_bytes.max(bytes.capacity());
                }
                Frame::Missing { oid } => {
                    assert_eq!(index, 7);
                    assert_eq!(oid, &oids[7]);
                }
                Frame::Oversized { oid, size } => {
                    assert_eq!(index, 13);
                    assert_eq!(oid, &oids[13]);
                    assert_eq!(*size, (blob_size * 2) as u64);
                }
            }
            seen_indices.push(index);
            drop(frame);
            in_flight.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        })
        .await
        .expect("stream_wave");

    assert_eq!(seen_indices, (0..count).collect::<Vec<_>>());
    assert_eq!(peak_live_frames, 1, "at most one frame buffer at a time");
    assert_eq!(peak_live_bytes, blob_size);

    // Even when all frames arrive in one coalesced stdout read, `wave` and
    // `parse_chunk` preserve exact order and single-frame emission.
    let combined: Vec<u8> = chunks.into_iter().flatten().collect();
    let coalesced = Arc::new(StreamGit {
        chunks: vec![combined],
        chunks_sent: Arc::new(AtomicUsize::new(0)),
        in_flight_frames: Arc::new(AtomicUsize::new(0)),
    });
    let wave_source = mock_source(&home.0, coalesced, Arc::new(NeverCancel));
    let wave_session = wave_source
        .open("octo", "demo")
        .await
        .expect("wave session");
    let collected = wave_session.wave(oids, blob_size).await.expect("wave");
    assert_eq!(collected.len(), count);
}

#[tokio::test]
async fn stream_wave_stops_cleanly_on_callback_error_and_cancellation() {
    // 1. Direct `parse_chunk` check on a multi-frame buffer: an error on frame 1
    // stops before frame 2's header or body is parsed.
    let multi: Vec<u8> = (0..4)
        .flat_map(|index| cat_file_blob(&oid_n(index), b"payload\nline2"))
        .collect();
    let mut parser = FrameParser::new(64);
    let mut index = 0_usize;
    let mut stopped = None;
    let mut visited = Vec::new();
    let err = parse_chunk(
        &mut parser,
        &multi,
        &mut index,
        &mut stopped,
        &mut |at, _frame| {
            visited.push(at);
            if at == 1 {
                return Err(GitError::new(ErrorCode::ExecutionFailed, "abort after 1"));
            }
            Ok(())
        },
    )
    .expect_err("callback failure stops parse_chunk");
    assert_eq!(visited, vec![0, 1]);
    assert_eq!(err.code, ErrorCode::ExecutionFailed);
    assert_eq!(err.message, "abort after 1");

    // 2. End-to-end `BlobSession::stream_wave` callback error stops reading later chunks.
    let home = Fixture::new();
    let oids: Vec<String> = (0..5).map(oid_n).collect();
    let chunks: Vec<Vec<u8>> = oids
        .iter()
        .map(|oid| cat_file_blob(oid, b"hello"))
        .collect();
    let chunks_sent = Arc::new(AtomicUsize::new(0));
    let git = Arc::new(StreamGit {
        chunks: chunks.clone(),
        chunks_sent: Arc::clone(&chunks_sent),
        in_flight_frames: Arc::new(AtomicUsize::new(0)),
    });
    let source = mock_source(&home.0, git, Arc::new(NeverCancel));
    let session = source.open("octo", "demo").await.expect("session");
    let mut delivered = Vec::new();
    let failure = session
        .stream_wave(oids.clone(), 64, |at, _frame| {
            delivered.push(at);
            if at == 1 {
                return Err(GitError::new(ErrorCode::ExecutionFailed, "halt wave"));
            }
            Ok(())
        })
        .await
        .expect_err("callback error halts stream_wave");
    assert_eq!(failure.code, ErrorCode::ExecutionFailed);
    assert_eq!(failure.message, "halt wave");
    assert_eq!(delivered, vec![0, 1]);
    assert_eq!(
        chunks_sent.load(Ordering::SeqCst),
        2,
        "chunks 2..5 are never read after callback error"
    );
    drop(session);
    assert!(
        std::fs::read_dir(home.0.join("tmp").join("materialize-git"))
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(true),
        "throwaway store is cleaned up on drop"
    );

    // 3. Cooperative cancellation raised during `on_frame` halts before the next frame.
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let git = Arc::new(StreamGit {
        chunks,
        chunks_sent: Arc::new(AtomicUsize::new(0)),
        in_flight_frames: Arc::new(AtomicUsize::new(0)),
    });
    let source = mock_source(&home.0, git, Arc::new(FlagCancel(Arc::clone(&cancel_flag))));
    let session = source.open("octo", "demo").await.expect("session");
    let mut before_cancel = Vec::new();
    let cancelled = session
        .stream_wave(oids, 64, |at, _frame| {
            before_cancel.push(at);
            if at == 1 {
                cancel_flag.store(true, Ordering::SeqCst);
            }
            Ok(())
        })
        .await
        .expect_err("cancellation stops stream_wave");
    assert_eq!(cancelled.code, ErrorCode::Cancelled);
    assert_eq!(before_cancel, vec![0, 1]);
}
