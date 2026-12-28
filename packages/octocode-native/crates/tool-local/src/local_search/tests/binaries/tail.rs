//! A deferred hit before a large binary tail: the page reconstructs the
//! hit from the stored scan, the drain stays cancellable, and the tail's
//! bytes stay bound by the source digest.
use super::*;
use crate::local_search::sources::Expected;
use crate::local_search::{executor, verify};
use octocode_contract_types::ErrorCode;
use octocode_engine::types::TextSearchFile;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use std::io::{Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Reconstruct `file`'s first row from its source under `cancel`, as a
/// fresh scan's page does; returns the rows it withheld.
fn materialize_first_row<C: CancellationCheck>(
    request: &LocalSearchQuery,
    policy: &PathPolicy,
    root: &std::path::Path,
    security: &ContentSecurity,
    cancel: &C,
    file: &mut TextSearchFile,
) -> Result<Vec<usize>, octocode_runtime_base::response::result::ToolError> {
    materialize_first_row_as(
        request,
        policy,
        root,
        security,
        cancel,
        file,
        Expected::Fresh,
    )
}

/// [`materialize_first_row`] with the page's `expected` source bytes.
fn materialize_first_row_as<C: CancellationCheck>(
    request: &LocalSearchQuery,
    policy: &PathPolicy,
    root: &std::path::Path,
    security: &ContentSecurity,
    cancel: &C,
    file: &mut TextSearchFile,
    expected: Expected,
) -> Result<Vec<usize>, octocode_runtime_base::response::result::ToolError> {
    let expected = |_: &std::path::Path| expected;
    let scope = verify::PageScope {
        query: request,
        paths: policy,
        output_root: root,
        expected_digest: &expected,
        security,
        cancel,
        judged: &verify::JudgedWindows::default(),
        outlines: None,
    };
    verify::materialize(&scope, file, 0..1)
}

#[test]
fn deferred_hit_before_a_large_binary_tail_remains_readable_and_binds_the_tail() {
    let root = tempfile::tempdir().expect("fixture");
    let path = root.path().join("binary-tail.txt");
    let mut source = fs::File::create(&path).expect("create");
    source.write_all(b"needle before binary\n").expect("prefix");
    // The NUL lies past the first block, so the cut is a `binaryQuit`.
    source
        .write_all(
            "filler line\n"
                .repeat(octocode_engine::text::SNIFF_BYTES / 12 + 1)
                .as_bytes(),
        )
        .expect("filler");
    source.write_all(b"\0").expect("nul");
    let chunk = vec![b'x'; 64 * 1024];
    for _ in 0..(65 * 16) {
        source.write_all(&chunk).expect("newline-free tail");
    }
    drop(source);
    let (policy, security) = policy_for(root.path());
    let request = ls_query(
        serde_json::json!({"path":path,"matchString":["needle"]}),
        None,
    );
    let scan = executor::scan_query(&request, &policy, &NeverCancel, (None, None))
        .expect("engine accepts the binary prefix");
    assert_eq!(scan.parsed.files.len(), 1);
    assert_eq!(scan.parsed.files[0].matches.len(), 1);
    assert!(scan.parsed.files[0].matches[0].deferred.is_some());
    assert!(
        scan.parsed
            .stats
            .cap_reasons
            .contains(&octocode_engine::types::CapReason::BinaryQuit)
    );
    let original = scan.parsed.files[0].clone();
    let mut reconstructed = original.clone();
    materialize_first_row(
        &request,
        &policy,
        root.path(),
        &security,
        &NeverCancel,
        &mut reconstructed,
    )
    .expect("unchanged binary tail does not prevent reconstructing the earlier hit");
    assert_eq!(reconstructed.matches[0].value, "needle before binary");

    let alternates = crate::local_search::probes::Alternates::new(&request, &scan);
    let result = executor::page_of(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &request,
        (&policy, &security),
        &NeverCancel,
        scan,
        &alternates,
    )
    .expect("unchanged binary tail is hashed without buffering it as a line");
    let mut owned_scan = executor::scan_query(&request, &policy, &NeverCancel, (None, None))
        .expect("baseline scan plan");
    let mut options = executor::search_options(&request, &path.canonicalize().expect("real path"));
    options.values = octocode_engine::types::SourceValues::Hashed;
    owned_scan.parsed =
        executor::scan(&request, &policy, options, &policy.identity(), &NeverCancel)
            .expect("owned engine baseline")
            .parsed;
    assert_eq!(owned_scan.parsed.files[0].matches[0].deferred, None);
    assert_eq!(
        owned_scan.parsed.files[0].matches[0].value,
        "needle before binary"
    );
    owned_scan.reusable = None;
    let owned = executor::page_of(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &request,
        (&policy, &security),
        &NeverCancel,
        owned_scan,
        &alternates,
    )
    .expect("owned page preserves the existing conservative secret guard");
    assert_eq!(
        result, owned,
        "deferred reconstruction preserves the complete owned page, including redaction"
    );

    struct CancelDuringDrain(AtomicUsize);
    impl CancellationCheck for CancelDuringDrain {
        fn check(&self) -> Result<(), String> {
            if self.0.fetch_add(1, Ordering::Relaxed) >= 32 {
                Err("tail-drain-cancel".into())
            } else {
                Ok(())
            }
        }
    }
    let cancel = CancelDuringDrain(AtomicUsize::new(0));
    let error = materialize_first_row(
        &request,
        &policy,
        root.path(),
        &security,
        &cancel,
        &mut original.clone(),
    )
    .expect_err("digest-only drain remains cancellable");
    assert!(format!("{error:?}").contains("tail-drain-cancel"));

    let mut source = fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("open tail");
    source.seek(SeekFrom::End(-1)).expect("last byte");
    source.write_all(b"z").expect("same-size tail edit");
    drop(source);
    // Even unshown tail bytes stay bound by the source digest: a fresh page
    // withholds the value, and a stored scan restarts.
    let mut fresh = original.clone();
    let withheld = materialize_first_row(
        &request,
        &policy,
        root.path(),
        &security,
        &NeverCancel,
        &mut fresh,
    )
    .expect("a fresh page withholds rather than fails");
    assert_eq!(withheld, vec![0]);
    assert!(
        !fresh.matches[0].value.contains("REDACTED"),
        "{:?}",
        fresh.matches[0].value
    );
    assert_eq!(fresh.matches[0].deferred, None);
    let stored = original.source.map(|source| source.digest);
    assert!(stored.is_some(), "the scan hashed the file");
    let error = materialize_first_row_as(
        &request,
        &policy,
        root.path(),
        &security,
        &NeverCancel,
        &mut original.clone(),
        Expected::Stored(stored),
    )
    .expect_err("a stored scan restarts");
    assert_eq!(error.code, ErrorCode::StaleSnapshot);
}
