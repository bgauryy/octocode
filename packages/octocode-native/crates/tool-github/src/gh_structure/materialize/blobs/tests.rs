use super::{Blobs, EntryKind, Fetched, TreeEntry, wave_len};
use crate::gh_git::blobs::{BlobSource, Frame};
use crate::gh_git::{
    GitConfig, GitError, GitOutput, GitRunControl, GitRunRequest, GitRunner, GitSetup,
};
use octocode_contract_types::ErrorCode;
use octocode_github::{GitHubBudget, GitHubEndpoint, GitLimiter, ProviderError, ProviderErrorKind};
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::policy::path::{PathPolicy, PathPolicyConfig};
use octocode_runtime_base::test_support::Fixture;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct WaveGit {
    chunks: Vec<Vec<u8>>,
    fail_fetch: AtomicBool,
    fetches: AtomicUsize,
    in_flight: Arc<AtomicUsize>,
}

impl GitRunner for WaveGit {
    fn run(
        &self,
        request: &GitRunRequest<'_>,
        _control: &GitRunControl<'_>,
    ) -> Result<GitOutput, GitError> {
        if request.label == "fetch blobs" {
            self.fetches.fetch_add(1, Ordering::SeqCst);
            if self.fail_fetch.load(Ordering::SeqCst) {
                return Err(GitError::new(ErrorCode::GitFailed, "server refused sha"));
            }
        }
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
            sink(chunk)?;
            assert_eq!(self.in_flight.load(Ordering::SeqCst), 0);
        }
        Ok(GitOutput {
            stdout: String::new(),
            stderr: String::new(),
        })
    }
}

fn source(home: &Path, git: Arc<dyn GitRunner>) -> BlobSource {
    let endpoint = GitHubEndpoint::new(url::Url::parse("https://api.github.com").expect("url"))
        .expect("endpoint");
    BlobSource::new(Arc::new(GitSetup {
        config: GitConfig::persistent(home),
        endpoint,
        git_limiter: GitLimiter::new(GitHubBudget::relaxed(), None),
        credential: None,
        cancellation: Arc::new(NeverCancel),
        deadline: Instant::now() + Duration::from_secs(30),
        path_policy: PathPolicy::new(PathPolicyConfig::default()).expect("policy"),
        git,
    }))
    .expect("source")
}

fn frame_bytes(oid: &str, body: &[u8]) -> Vec<u8> {
    let mut raw = format!("{oid} blob {}\n", body.len()).into_bytes();
    raw.extend_from_slice(body);
    raw.push(b'\n');
    raw
}

#[tokio::test]
async fn stream_wave_and_wave_deliver_frames_with_single_blob_residency() {
    let home = Fixture::new();
    let oid_a = format!("{:040x}", 1);
    let oid_b = format!("{:040x}", 2);
    let oid_c = format!("{:040x}", 3);
    let in_flight = Arc::new(AtomicUsize::new(0));
    let git = Arc::new(WaveGit {
        chunks: vec![
            frame_bytes(&oid_a, b"alpha"),
            format!("{oid_b} missing\n").into_bytes(),
            frame_bytes(&oid_c, b"oversized-body"),
        ],
        fail_fetch: AtomicBool::new(false),
        fetches: AtomicUsize::new(0),
        in_flight: Arc::clone(&in_flight),
    });
    let blob_source = source(&home.0, git);
    let mut blobs = Blobs::new(Some(&blob_source));

    let mut observed = Vec::new();
    let served = blobs
        .stream_wave(
            "octo",
            "demo",
            vec![oid_a.clone(), oid_b.clone(), oid_c.clone()],
            8,
            |index, frame| {
                assert_eq!(in_flight.fetch_add(1, Ordering::SeqCst), 0);
                let summary = match frame {
                    Frame::Blob { oid, bytes } => (index, oid, Some(bytes.len())),
                    Frame::Missing { oid } => (index, oid, None),
                    Frame::Oversized { oid, .. } => (index, oid, Some(usize::MAX)),
                };
                observed.push(summary);
                in_flight.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            },
        )
        .await
        .expect("stream_wave");
    assert!(served);
    assert_eq!(
        observed,
        vec![
            (0, oid_a.clone(), Some(5)),
            (1, oid_b.clone(), None),
            (2, oid_c.clone(), Some(usize::MAX)),
        ]
    );

    let map = blobs
        .wave("octo", "demo", vec![oid_a.clone(), oid_b, oid_c.clone()], 8)
        .await
        .expect("wave");
    assert_eq!(map.len(), 2);
    assert!(matches!(map.get(&oid_a), Some(Fetched::Bytes(bytes)) if bytes.as_ref() == b"alpha"));
    assert!(matches!(map.get(&oid_c), Some(Fetched::Oversized)));
}

#[tokio::test]
async fn stream_wave_propagates_callback_errors_and_disables_git_on_refusal() {
    let home = Fixture::new();
    let oid_a = format!("{:040x}", 10);
    let oid_b = format!("{:040x}", 11);
    let git = Arc::new(WaveGit {
        chunks: vec![frame_bytes(&oid_a, b"one"), frame_bytes(&oid_b, b"two")],
        fail_fetch: AtomicBool::new(false),
        fetches: AtomicUsize::new(0),
        in_flight: Arc::new(AtomicUsize::new(0)),
    });
    let blob_source = source(&home.0, Arc::clone(&git) as Arc<dyn GitRunner>);
    let mut blobs = Blobs::new(Some(&blob_source));

    let err = blobs
        .stream_wave(
            "octo",
            "demo",
            vec![oid_a.clone(), oid_b],
            64,
            |index, _frame| {
                if index == 0 {
                    return Err(ProviderError::new(
                        ProviderErrorKind::Cancelled,
                        "caller stopped",
                    ));
                }
                Ok(())
            },
        )
        .await
        .expect_err("callback error propagates");
    assert_eq!(err.kind, ProviderErrorKind::Cancelled);

    // Non-terminal git failure disables git for subsequent waves so REST takes over.
    git.fail_fetch.store(true, Ordering::SeqCst);
    let fallback = blobs
        .wave("octo", "demo", vec![oid_a.clone()], 64)
        .await
        .expect("refused fetch falls back cleanly");
    assert!(fallback.is_empty());
    let fetches_after_refusal = git.fetches.load(Ordering::SeqCst);
    let second = blobs
        .wave("octo", "demo", vec![oid_a], 64)
        .await
        .expect("later waves skip git");
    assert!(second.is_empty());
    assert_eq!(git.fetches.load(Ordering::SeqCst), fetches_after_refusal);

    // `wave_len` continues to bound waves at `read_limit` while skipping credential paths.
    let entries = vec![
        TreeEntry {
            path: ".env".into(),
            kind: EntryKind::File,
            size: Some(900),
            oid: None,
        },
        TreeEntry {
            path: "a.rs".into(),
            kind: EntryKind::File,
            size: Some(600),
            oid: None,
        },
        TreeEntry {
            path: "b.rs".into(),
            kind: EntryKind::File,
            size: Some(600),
            oid: None,
        },
        TreeEntry {
            path: "c.rs".into(),
            kind: EntryKind::File,
            size: Some(600),
            oid: None,
        },
    ];
    assert_eq!(wave_len(&entries, 1_000), 3);
}

struct CheckpointGit {
    blobs_by_oid: std::collections::HashMap<String, Vec<u8>>,
    cancel_after_streamed: Option<usize>,
    fetched_waves: std::sync::Mutex<Vec<Vec<String>>>,
}

impl CheckpointGit {
    fn parse_oids(stdin: Option<&[u8]>) -> Vec<String> {
        std::str::from_utf8(stdin.unwrap_or_default())
            .expect("utf8 stdin")
            .lines()
            .filter(|line| !line.is_empty())
            .map(ToOwned::to_owned)
            .collect()
    }
}

impl GitRunner for CheckpointGit {
    fn run(
        &self,
        request: &GitRunRequest<'_>,
        _control: &GitRunControl<'_>,
    ) -> Result<GitOutput, GitError> {
        if request.label == "fetch blobs" {
            let oids = Self::parse_oids(request.stdin);
            self.fetched_waves
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(oids);
        }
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
        request: &GitRunRequest<'_>,
        _control: &GitRunControl<'_>,
        sink: &mut (dyn FnMut(&[u8]) -> Result<(), GitError> + Send),
    ) -> Result<GitOutput, GitError> {
        let oids = Self::parse_oids(request.stdin);
        for (streamed, oid) in oids.iter().enumerate() {
            let body = self.blobs_by_oid.get(oid).expect("known blob oid");
            if self.cancel_after_streamed == Some(streamed) {
                // Emit an incomplete header + truncated body prefix for the next
                // blob before cancelling, proving partially streamed blobs are
                // never written or marked complete in the manifest.
                let partial = format!("{oid} blob {}\npartial", body.len());
                sink(partial.as_bytes())?;
                return Err(GitError::new(
                    ErrorCode::Cancelled,
                    "cancelled after 5 verified blobs",
                ));
            }
            sink(&frame_bytes(oid, body))?;
        }
        Ok(GitOutput {
            stdout: String::new(),
            stderr: String::new(),
        })
    }
}

#[tokio::test]
async fn interrupted_materialize_checkpoints_verified_blobs_and_retries_only_remaining_blobs() {
    use super::super::{Snapshot, materialize_root, materialize_tree};
    use octocode_github::RequestContext;
    use octocode_io::budget::RequestBudget;

    let server = wiremock::MockServer::start().await;
    let provider = crate::gh_shared::test_support::one_shot_provider(&server);
    let commit = "2222222222222222222222222222222222222222";

    let mut entries = Vec::with_capacity(10);
    let mut blobs_by_oid = std::collections::HashMap::with_capacity(10);
    for index in 0_usize..10 {
        let oid = format!("{:040x}", 100 + index);
        let body = format!("pub const ITEM_{index}: usize = {index};\n").into_bytes();
        entries.push(TreeEntry {
            path: format!("src/f{index:02}.rs"),
            kind: EntryKind::File,
            size: Some(body.len() as u64),
            oid: Some(oid.clone()),
        });
        blobs_by_oid.insert(oid, body);
    }

    let interrupted_home = Fixture::new();
    let first_git = Arc::new(CheckpointGit {
        blobs_by_oid: blobs_by_oid.clone(),
        cancel_after_streamed: Some(5),
        fetched_waves: std::sync::Mutex::new(Vec::new()),
    });
    let first_source = source(
        &interrupted_home.0,
        Arc::clone(&first_git) as Arc<dyn GitRunner>,
    );
    let first_snapshot = Snapshot {
        root: &interrupted_home.0,
        owner: "octo",
        repo: "demo",
        commit,
        blobs: Some(&first_source),
    };
    let first_ctx = RequestContext::new(
        RequestBudget::with_timeout(Duration::from_secs(10), 64 * 1024),
        None,
    );

    let err = materialize_tree(&provider, &first_snapshot, &entries, 0, "", &first_ctx)
        .await
        .expect_err("first materialize cancels mid-wave after 5 blobs");
    assert_eq!(err.kind, ProviderErrorKind::Cancelled);

    // Inspect on-disk checkpoint immediately after interruption: exactly the
    // first 5 verified blobs exist on disk and in `<commit>.manifest.json`,
    // while the partially streamed 6th blob (`f05.rs`) and `f06..f09` are absent.
    let snapshot_parent = materialize_root(&interrupted_home.0)
        .join("octo")
        .join("demo");
    let snapshot_dir = snapshot_parent.join(commit);
    let checkpoint_manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(snapshot_parent.join(format!("{commit}.manifest.json")))
            .expect("checkpoint manifest"),
    )
    .expect("manifest json");
    let checkpoint_files = checkpoint_manifest["files"]
        .as_object()
        .expect("files object");
    assert_eq!(checkpoint_files.len(), 5);
    for (index, entry) in entries.iter().enumerate().take(5) {
        let rel = format!("src/f{index:02}.rs");
        assert!(checkpoint_files.contains_key(&rel), "missing {rel}");
        let expected_oid = entry.oid.as_ref().expect("oid");
        assert_eq!(
            std::fs::read(snapshot_dir.join(&rel)).expect("verified file on disk"),
            blobs_by_oid[expected_oid]
        );
    }
    for index in 5_usize..10 {
        let rel = format!("src/f{index:02}.rs");
        assert!(
            !checkpoint_files.contains_key(&rel),
            "unverified {rel} must not be marked complete"
        );
        assert!(
            !snapshot_dir.join(&rel).exists(),
            "unverified {rel} must not be written"
        );
    }

    // Retry with a fresh cancellation budget: only the remaining 5 blobs may be
    // requested from `BlobSession` (`0` duplicate fetches of `0..5`).
    let retry_git = Arc::new(CheckpointGit {
        blobs_by_oid: blobs_by_oid.clone(),
        cancel_after_streamed: None,
        fetched_waves: std::sync::Mutex::new(Vec::new()),
    });
    let retry_source = source(
        &interrupted_home.0,
        Arc::clone(&retry_git) as Arc<dyn GitRunner>,
    );
    let retry_snapshot = Snapshot {
        root: &interrupted_home.0,
        owner: "octo",
        repo: "demo",
        commit,
        blobs: Some(&retry_source),
    };
    let retry_ctx = RequestContext::new(
        RequestBudget::with_timeout(Duration::from_secs(10), 64 * 1024),
        None,
    );
    let retried = materialize_tree(&provider, &retry_snapshot, &entries, 0, "", &retry_ctx)
        .await
        .expect("retry succeeds")
        .expect("materialized outcome");

    let retry_waves = retry_git
        .fetched_waves
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let mut expected_remaining_oids = entries[5..]
        .iter()
        .map(|entry| entry.oid.clone().expect("oid"))
        .collect::<Vec<_>>();
    expected_remaining_oids.sort_unstable();
    assert_eq!(
        retry_waves,
        vec![expected_remaining_oids],
        "retry must fetch only the 5 missing blobs and 0 already-checkpointed blobs"
    );

    // Compare the completed snapshot against a clean, non-interrupted 10-blob run.
    let clean_home = Fixture::new();
    let clean_git = Arc::new(CheckpointGit {
        blobs_by_oid: blobs_by_oid.clone(),
        cancel_after_streamed: None,
        fetched_waves: std::sync::Mutex::new(Vec::new()),
    });
    let clean_source = source(&clean_home.0, clean_git);
    let clean_snapshot = Snapshot {
        root: &clean_home.0,
        owner: "octo",
        repo: "demo",
        commit,
        blobs: Some(&clean_source),
    };
    let clean_ctx = RequestContext::new(
        RequestBudget::with_timeout(Duration::from_secs(10), 64 * 1024),
        None,
    );
    let clean = materialize_tree(&provider, &clean_snapshot, &entries, 0, "", &clean_ctx)
        .await
        .expect("clean run succeeds")
        .expect("clean outcome");

    assert_eq!(retried.gap, clean.gap);
    assert_eq!(retried.next_offset, clean.next_offset);
    assert_eq!(retried.retryable, clean.retryable);
    assert_eq!(retried.warnings, clean.warnings);
    assert_eq!(
        retried.location["coverage"],
        serde_json::json!({"state": "complete"})
    );
    assert_eq!(retried.location["coverage"], clean.location["coverage"]);
    assert_eq!(retried.location["skipped"], clean.location["skipped"]);

    let clean_parent = materialize_root(&clean_home.0).join("octo").join("demo");
    let clean_dir = clean_parent.join(commit);
    for entry in &entries {
        assert_eq!(
            std::fs::read(snapshot_dir.join(&entry.path)).expect("retried file"),
            std::fs::read(clean_dir.join(&entry.path)).expect("clean file")
        );
    }
    let retried_manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(snapshot_parent.join(format!("{commit}.manifest.json")))
            .expect("retried manifest"),
    )
    .expect("retried manifest json");
    let clean_manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(clean_parent.join(format!("{commit}.manifest.json")))
            .expect("clean manifest"),
    )
    .expect("clean manifest json");
    assert_eq!(retried_manifest, clean_manifest);
}
