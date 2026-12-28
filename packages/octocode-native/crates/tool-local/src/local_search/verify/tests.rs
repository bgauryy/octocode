//! Tests for settled `CutFile` sharing across `outline_for_cut` + `verify_shown`,
//! `BEFORE_CHECK` race invalidation (`G3`), single-open `guard_source_secrets`,
//! and zero-clone per-row rewrite tracking.
use super::guard::guard_opens_of;
use super::{BEFORE_CHECK, cut_reads_of};
use crate::local_search::sources::Expected;
use octocode_engine::types::{SearchedSource, TextSearchFile, TextSearchMatch};
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::security::ContentSecurity;
use serde_json::json;
use std::path::Path;

fn register_before_check(file: &Path, write: impl FnOnce() + Send + 'static) {
    let canonical = std::fs::canonicalize(file).expect("canonical source");
    BEFORE_CHECK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push((canonical, Box::new(write)));
}

#[test]
fn settled_shown_files_reuse_cut_bytes_once_and_skip_guard_reopen() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut canonical_files = Vec::new();
    for idx in 0..8 {
        let file = dir.path().join(format!("mod_{idx}.rs"));
        std::fs::write(
            &file,
            format!("pub fn item_{idx}() {{\n    let needle = {idx};\n}}\n"),
        )
        .expect("write fixture");
        canonical_files.push(std::fs::canonicalize(&file).expect("canonical"));
    }
    octocode_engine::stamp::settle_written_so_far();

    let (paths, security) = octocode_runtime_base::test_support::simple_policy(dir.path());
    let query: octocode_contract_types::LocalSearchQuery = serde_json::from_value(json!({
        "path": dir.path(),
        "matchString": ["needle"]
    }))
    .expect("valid query");

    let result = crate::local_search::execute_local_search(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &query,
        &paths,
        &security,
        &NeverCancel,
        None,
    )
    .expect("search succeeds");

    let row = result.to_row().expect("row");
    let served_files = row["files"].as_array().expect("files array");
    assert_eq!(served_files.len(), 8);

    for canonical in &canonical_files {
        assert_eq!(
            cut_reads_of(canonical),
            1,
            "outline_for_cut reads settled shown file once: {}",
            canonical.display()
        );
        assert_eq!(
            guard_opens_of(canonical),
            0,
            "verify_shown reuses settled CutFile bytes without reopening: {}",
            canonical.display()
        );
    }
}

#[test]
fn before_check_mutation_invalidates_settled_cut_bytes_and_falls_back_to_fresh_guard() {
    let dir = tempfile::tempdir().expect("tempdir");
    let clean = dir.path().join("clean.rs");
    let raced = dir.path().join("raced.rs");
    std::fs::write(&clean, "pub fn keep() {\n    let needle = 1;\n}\n").expect("write clean");
    std::fs::write(&raced, "pub fn swap() {\n    let needle = 2;\n}\n").expect("write raced");
    let canonical_clean = std::fs::canonicalize(&clean).expect("canonical clean");
    let canonical_raced = std::fs::canonicalize(&raced).expect("canonical raced");
    octocode_engine::stamp::settle_written_so_far();

    let secret_token = format!("ghp_{}", "A1b2C3d4E5".repeat(4).get(..36).expect("token"));
    let secret_for_hook = secret_token.clone();
    let raced_for_hook = canonical_raced.clone();
    register_before_check(&raced, move || {
        std::fs::write(
            &raced_for_hook,
            format!("pub fn swap() {{\n    let needle = \"{secret_for_hook}\";\n}}\n"),
        )
        .expect("rewrite raced file inside BEFORE_CHECK");
    });

    let (paths, security) = octocode_runtime_base::test_support::simple_policy(dir.path());
    let query: octocode_contract_types::LocalSearchQuery = serde_json::from_value(json!({
        "path": dir.path(),
        "matchString": ["needle"]
    }))
    .expect("valid query");

    let result = crate::local_search::execute_local_search(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &query,
        &paths,
        &security,
        &NeverCancel,
        None,
    )
    .expect("search succeeds after fresh guard fallback");
    let rendered = serde_json::to_string(&result).expect("json");
    assert!(
        !rendered.contains(&secret_token),
        "BEFORE_CHECK-injected secret must be redacted via fresh guard, never bypassed by CutFile: {rendered}"
    );
    assert_eq!(
        guard_opens_of(&canonical_clean),
        0,
        "untouched settled sibling still reuses CutFile bytes"
    );
    assert_eq!(
        guard_opens_of(&canonical_raced),
        1,
        "BEFORE_CHECK-mutated file must reopen via guard_source_secrets once"
    );
}

#[test]
fn guard_source_secrets_opens_cold_whole_source_once_and_tracks_exact_rewritten_rows() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("mixed.rs");
    let secret_token = format!("ghp_{}", "A1b2C3d4E5".repeat(4).get(..36).expect("token"));
    let body = format!("let plain = 42;\nlet token = \"{secret_token}\";\n");
    std::fs::write(&source, &body).expect("write mixed source");
    let canonical = std::fs::canonicalize(&source).expect("canonical");

    let security = ContentSecurity::new();
    let digest = octocode_engine::digest::sha256_digest(body.as_bytes());
    let mut file = TextSearchFile {
        path: "mixed.rs".to_owned(),
        matches: vec![
            TextSearchMatch {
                line: 1,
                first_line: 1,
                last_line: None,
                column: 4,
                byte_offset: 4,
                match_len: 5,
                value: "let plain = 42;".to_owned(),
                deferred: None,
                value_digest: TextSearchMatch::digest_of("let plain = 42;"),
                rank: Some(0),
                window_start: None,
            },
            TextSearchMatch {
                line: 2,
                first_line: 2,
                last_line: None,
                column: 4,
                byte_offset: 20,
                match_len: 5,
                value: format!("let token = \"{secret_token}\";"),
                deferred: None,
                value_digest: TextSearchMatch::digest_of(&format!(
                    "let token = \"{secret_token}\";"
                )),
                rank: Some(0),
                window_start: None,
            },
        ],
        match_count: 2,
        term_counts: Vec::new(),
        sort_time: None,
        counted: Default::default(),
        source: Some(SearchedSource {
            size: body.len() as u64,
            modified: None,
            digest,
            lines: Some(2),
        }),
    };

    let hidden = super::HiddenRows::default();
    let (verified, rewritten) = super::guard::guard_source_secrets_noting(
        &mut file,
        &canonical,
        Expected::Fresh,
        0..2,
        &super::ValueCheck {
            security: &security,
            shape: super::RowShape::Lines(Default::default()),
            cancel: &NeverCancel,
            judged: None,
            hidden: &hidden,
        },
    )
    .expect("guard succeeds");

    assert_eq!(verified, super::Verification::Verified);
    assert_eq!(
        guard_opens_of(&canonical),
        1,
        "guard_source_secrets opens a cold <= whole_source file exactly once"
    );
    assert_eq!(
        rewritten,
        vec![1],
        "only the secret-bearing row was rewritten; the clean row stays untouched"
    );
    assert_eq!(file.matches[0].value, "let plain = 42;");
    assert!(file.matches[1].value.contains("REDACTED"));
}

#[test]
fn verify_shown_parallelizes_cold_shown_files_and_folds_errors_and_redactions_in_file_order() {
    let dir = tempfile::tempdir().expect("tempdir");
    let secret_token = format!("ghp_{}", "Z9y8X7w6V5".repeat(4).get(..36).expect("token"));

    let mut files = Vec::new();
    let mut shown = Vec::new();
    let mut expected_outlines = Vec::new();
    for idx in 0..16 {
        let rel = format!("file_{idx:02}.rs");
        let full = dir.path().join(&rel);
        if idx == 2 || idx == 11 {
            // Files removed after scan: `first_error` must deterministically report `file_02.rs`.
            files.push(TextSearchFile {
                path: rel,
                matches: vec![TextSearchMatch {
                    line: 1,
                    first_line: 1,
                    last_line: None,
                    column: 0,
                    byte_offset: 0,
                    match_len: 6,
                    value: "needle".to_owned(),
                    deferred: None,
                    value_digest: TextSearchMatch::digest_of("needle"),
                    rank: Some(0),
                    window_start: None,
                }],
                match_count: 1,
                term_counts: Vec::new(),
                sort_time: None,
                counted: octocode_engine::types::FileCounts {
                    occurrences: 1,
                    lines: 1,
                    masked: 0,
                },
                source: None,
            });
            shown.push((idx, 0..1));
            continue;
        }
        let line = if idx % 5 == 0 {
            format!("    let needle = \"{secret_token}\";")
        } else {
            format!("    let needle = {idx};")
        };
        let body = format!("pub fn fn_{idx}() {{\n{line}\n}}\n");
        std::fs::write(&full, &body).expect("write source");
        expected_outlines.push(full);
        files.push(TextSearchFile {
            path: rel,
            matches: vec![TextSearchMatch {
                line: 2,
                first_line: 2,
                last_line: None,
                column: 8,
                byte_offset: u32::try_from(body.find("let needle").expect("needle") + 4)
                    .expect("offset"),
                match_len: 6,
                value: line.clone(),
                deferred: None,
                value_digest: TextSearchMatch::digest_of(&line),
                rank: Some(0),
                window_start: None,
            }],
            match_count: 1,
            term_counts: Vec::new(),
            sort_time: None,
            counted: octocode_engine::types::FileCounts {
                occurrences: 1,
                lines: 1,
                masked: 0,
            },
            source: Some(SearchedSource {
                size: body.len() as u64,
                modified: None,
                digest: octocode_engine::digest::sha256_digest(body.as_bytes()),
                lines: Some(3),
            }),
        });
        shown.push((idx, 0..1));
    }

    let (paths, security) = octocode_runtime_base::test_support::simple_policy(dir.path());
    let query: octocode_contract_types::LocalSearchQuery = serde_json::from_value(json!({
        "path": dir.path(),
        "matchString": ["needle"]
    }))
    .expect("valid query");
    let expected = |_: &Path| Expected::Fresh;
    let judged = super::JudgedWindows::default();
    let scope = super::PageScope {
        query: &query,
        paths: &paths,
        output_root: dir.path(),
        expected_digest: &expected,
        security: &security,
        cancel: &NeverCancel,
        judged: &judged,
        outlines: None,
    };
    let layout = crate::local_search::layout::Layout {
        list: false,
        shown,
        more: false,
        total_items: 16,
        offset: 0,
        length: 16,
        row_unit: "lines",
        out_of_range: false,
        merge_context: None,
        walk: None,
    };
    let mut parsed = octocode_engine::types::TextSearchResult {
        files,
        stats: octocode_engine::types::TextSearchStats {
            match_count: Some(16),
            matched_lines: Some(16),
            files_matched: Some(16),
            ..Default::default()
        },
    };
    let mut redacted = super::Redacted::new();
    let withheld = super::Withheld::new();
    let mut cut = super::CutOutlines::default();
    let mut outlines = super::Outlines::new();

    let unverified = super::verify_shown(
        &scope,
        &mut parsed,
        &layout,
        (&mut redacted, &withheld),
        (&mut cut, &mut outlines),
    )
    .expect("parallel verify_shown succeeds");

    assert!(unverified, "gone files mark the page unverified");
    assert_eq!(parsed.stats.error_count, Some(2));
    assert!(
        parsed
            .stats
            .first_error
            .as_deref()
            .is_some_and(|msg| msg.contains("file_02.rs")),
        "first_error must deterministically record the earliest shown file index: {:?}",
        parsed.stats.first_error
    );
    assert_eq!(parsed.stats.files_matched, Some(14));
    assert_eq!(outlines.len(), expected_outlines.len());
    for idx in [0usize, 5, 10, 15] {
        assert!(
            parsed.files[idx].matches[0].value.contains("REDACTED"),
            "secret row in file_{idx:02}.rs must be redacted"
        );
        assert!(redacted.contains(&(format!("file_{idx:02}.rs"), 2, 8)));
    }
}

#[test]
fn large_utf16_and_post_text_nul_fail_closed_and_large_redacted_file_streams() {
    use octocode_runtime_base::security::SourceLimits;

    let dir = tempfile::tempdir().expect("tempdir");
    let token = format!("ghp_{}", "A1b2C3d4E5".repeat(4).get(..36).expect("token"));

    // Use a small SourceLimits (2 KiB) so the test exercises the `> whole_source`
    // streaming / fail-closed paths without writing multi-MiB fixtures.
    let small_limits = SourceLimits {
        whole_source: 2048,
        window: 1024,
        ..SourceLimits::REAL
    };
    let security = ContentSecurity::with_limits(small_limits);
    let paths = octocode_runtime_base::test_support::workspace_policy(dir.path());

    // 1. Large UTF-16LE file with a secret past whole_source: must fail closed
    //    (never fall back to raw unredacted search and never match the secret).
    let utf16_path = dir.path().join("wide.txt");
    let mut utf16_bytes = vec![0xFFu8, 0xFEu8];
    let body = format!("let token = \"{token}\";\n{}", "padding line\n".repeat(200));
    for unit in body.encode_utf16() {
        utf16_bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&utf16_path, &utf16_bytes).expect("write utf16");

    let utf16_query: octocode_contract_types::LocalSearchQuery = serde_json::from_value(json!({
        "path": utf16_path,
        "matchString": ["A1b2C3d4E5"]
    }))
    .expect("query");
    let utf16_out = crate::local_search::execute_local_search(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &utf16_query,
        &paths,
        &security,
        &NeverCancel,
        None,
    );
    match utf16_out {
        Ok(ok) => {
            let utf16_json = serde_json::to_string(&ok).expect("json");
            assert!(
                !utf16_json.contains(&token),
                "large UTF-16 secret must never leak: {utf16_json}"
            );
        }
        Err(err) => {
            assert!(
                err.message.contains("fail closed") && !err.message.contains(&token),
                "unexpected UTF-16 error: {err:?}"
            );
        }
    }

    // 2. Large file with > whole_source text prefix containing a secret followed
    //    by a NUL byte: must fail closed without leaking the secret.
    let nul_path = dir.path().join("post_nul.txt");
    let mut nul_bytes = format!("let token = \"{token}\";\n").into_bytes();
    while nul_bytes.len() <= 3000 {
        nul_bytes.extend_from_slice(b"filler line before nul\n");
    }
    nul_bytes.push(0);
    nul_bytes.extend_from_slice(b"binary tail");
    std::fs::write(&nul_path, &nul_bytes).expect("write post-nul");

    let nul_query: octocode_contract_types::LocalSearchQuery = serde_json::from_value(json!({
        "path": nul_path,
        "matchString": ["A1b2C3d4E5"]
    }))
    .expect("query");
    let nul_out = crate::local_search::execute_local_search(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &nul_query,
        &paths,
        &security,
        &NeverCancel,
        None,
    );
    match nul_out {
        Ok(ok) => {
            let nul_json = serde_json::to_string(&ok).expect("json");
            assert!(
                !nul_json.contains(&token),
                "post-text-NUL secret must never leak: {nul_json}"
            );
        }
        Err(err) => {
            assert!(
                err.message.contains("fail closed") && !err.message.contains(&token),
                "unexpected post-NUL error: {err:?}"
            );
        }
    }

    // 3. Large text file (> whole_source) with both a secret and a clean hit:
    //    streams via StreamedPatchedJudge (OwnedPatched), finds the clean hit,
    //    and redacts the secret.
    let stream_path = dir.path().join("streamed_large.rs");
    let mut text = format!("let secret = \"{token}\";\n");
    for idx in 0..120 {
        text.push_str(&format!("let clean_line_{idx} = {idx};\n"));
    }
    text.push_str("let needle_target = 42;\n");
    std::fs::write(&stream_path, &text).expect("write streamed");

    let stream_query: octocode_contract_types::LocalSearchQuery = serde_json::from_value(json!({
        "path": stream_path,
        "matchString": ["needle_target"]
    }))
    .expect("query");
    let stream_out = crate::local_search::execute_local_search(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &stream_query,
        &paths,
        &security,
        &NeverCancel,
        None,
    )
    .expect("streamed large search succeeds");
    let row = stream_out.to_row().expect("row");
    assert_eq!(row["files"].as_array().map(Vec::len), Some(1));
    assert!(
        !row.to_string().contains(&token),
        "streamed large file must keep secret redacted: {row}"
    );
}

#[test]
fn large_utf16_matches_clean_needle_while_redacting_secrets_without_leaking() {
    use octocode_runtime_base::security::SourceLimits;

    let dir = tempfile::tempdir().expect("tempdir");
    let token = format!("ghp_{}", "A1b2C3d4E5".repeat(4).get(..36).expect("token"));
    let small_limits = SourceLimits {
        whole_source: 2048,
        window: 1024,
        ..SourceLimits::REAL
    };
    let security = ContentSecurity::with_limits(small_limits);
    let paths = octocode_runtime_base::test_support::workspace_policy(dir.path());

    for (name, little_endian) in [("mixed_le.txt", true), ("mixed_be.txt", false)] {
        let path = dir.path().join(name);
        let mut bytes = if little_endian {
            vec![0xFFu8, 0xFEu8]
        } else {
            vec![0xFEu8, 0xFFu8]
        };
        let body = format!(
            "let token = \"{token}\";\n{}needle here\n",
            "padding line\n".repeat(200)
        );
        for unit in body.encode_utf16() {
            let pair = if little_endian {
                unit.to_le_bytes()
            } else {
                unit.to_be_bytes()
            };
            bytes.extend_from_slice(&pair);
        }
        std::fs::write(&path, &bytes).expect("write utf16");

        // Searching for the clean needle succeeds and finds the hit without leaking the secret.
        let clean_query: octocode_contract_types::LocalSearchQuery =
            serde_json::from_value(json!({
                "path": path,
                "matchString": ["needle here"]
            }))
            .expect("query");
        let clean_out = crate::local_search::execute_local_search(
            octocode_runtime_base::test_support::BUILD_IDENTITY,
            &clean_query,
            &paths,
            &security,
            &NeverCancel,
            None,
        )
        .expect("clean needle in large UTF-16 should match");
        let clean_row = clean_out.to_row().expect("row");
        assert_eq!(clean_row["matchCount"], 1, "{name}: {clean_row}");
        assert!(
            !clean_row.to_string().contains(&token),
            "{name}: secret must never leak on clean match: {clean_row}"
        );

        // Searching for the secret itself never matches or leaks it.
        let secret_query: octocode_contract_types::LocalSearchQuery =
            serde_json::from_value(json!({
                "path": path,
                "matchString": ["A1b2C3d4E5"]
            }))
            .expect("query");
        let secret_out = crate::local_search::execute_local_search(
            octocode_runtime_base::test_support::BUILD_IDENTITY,
            &secret_query,
            &paths,
            &security,
            &NeverCancel,
            None,
        )
        .expect("secret query succeeds with zero hits");
        let secret_row = secret_out.to_row().expect("row");
        assert_eq!(
            secret_row["files"].as_array().map(Vec::len),
            Some(0),
            "{name}: {secret_row}"
        );
        assert_eq!(secret_row["maskedSpans"], 1, "{name}: {secret_row}");
        assert!(
            !secret_row.to_string().contains(&token),
            "{name}: secret must never leak: {secret_row}"
        );

        // Searching for the synthetic REDACTED placeholder itself never matches.
        let placeholder_query: octocode_contract_types::LocalSearchQuery =
            serde_json::from_value(json!({
                "path": path,
                "matchString": ["REDACTED"]
            }))
            .expect("query");
        let placeholder_out = crate::local_search::execute_local_search(
            octocode_runtime_base::test_support::BUILD_IDENTITY,
            &placeholder_query,
            &paths,
            &security,
            &NeverCancel,
            None,
        )
        .expect("placeholder query succeeds with zero hits");
        let placeholder_row = placeholder_out.to_row().expect("row");
        assert_eq!(
            placeholder_row["files"].as_array().map(Vec::len),
            Some(0),
            "{name}: {placeholder_row}"
        );
        assert_eq!(
            placeholder_row["maskedSpans"], 1,
            "{name}: {placeholder_row}"
        );
    }
}

#[test]
fn pcre2_newline_pattern_without_multiline_returns_invalid_pattern() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("a.rs"), "foo\nbar\n").expect("write");
    let (paths, security) = octocode_runtime_base::test_support::simple_policy(dir.path());
    let query: octocode_contract_types::LocalSearchQuery = serde_json::from_value(json!({
        "path": dir.path(),
        "matchString": [r"(?<=foo)\nbar"],
        "regexEngine": "pcre2"
    }))
    .expect("query");
    let err = crate::local_search::execute_local_search(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &query,
        &paths,
        &security,
        &NeverCancel,
        None,
    )
    .expect_err("PCRE2 newline pattern without multiline must be rejected");
    assert_eq!(err.code, octocode_contract_types::ErrorCode::InvalidPattern);
}

#[test]
fn stamped_outlines_hit_avoids_second_guard_reopen_on_repeat_search() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("repeat_stamped.rs");
    std::fs::write(
        &file,
        "pub fn alpha() {\n    let needle_one = 1;\n    let needle_two = 2;\n}\n",
    )
    .expect("write");
    let canonical = std::fs::canonicalize(&file).expect("canonical");
    octocode_engine::stamp::settle_written_so_far();

    let (paths, security) = octocode_runtime_base::test_support::simple_policy(dir.path());
    // First search populates STAMPED_OUTLINES.
    let q1: octocode_contract_types::LocalSearchQuery = serde_json::from_value(json!({
        "path": dir.path(),
        "matchString": ["needle_one"]
    }))
    .expect("q1");
    let r1 = crate::local_search::execute_local_search(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &q1,
        &paths,
        &security,
        &NeverCancel,
        None,
    )
    .expect("q1 ok");
    assert_eq!(r1.to_row().expect("row")["matchCount"], 1);
    assert_eq!(guard_opens_of(&canonical), 0);

    // Second search for a different pattern hits STAMPED_OUTLINES (CutFile { bytes: None })
    // and must verify using the single read without reopening via guard_source_secrets.
    let q2: octocode_contract_types::LocalSearchQuery = serde_json::from_value(json!({
        "path": dir.path(),
        "matchString": ["needle_two"]
    }))
    .expect("q2");
    let r2 = crate::local_search::execute_local_search(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &q2,
        &paths,
        &security,
        &NeverCancel,
        None,
    )
    .expect("q2 ok");
    assert_eq!(r2.to_row().expect("row")["matchCount"], 1);
    assert_eq!(
        guard_opens_of(&canonical),
        0,
        "STAMPED_OUTLINES hit must materialize and guard from a single read without guard_source_secrets reopen"
    );

    // If a mutation races on a STAMPED_OUTLINES hit, stale pre-race bytes must
    // NOT be reused: the fresh guard read must observe and redact the new secret.
    let secret_token = format!("ghp_{}", "Z9y8X7w6V5".repeat(4).get(..36).expect("token"));
    let secret_for_hook = secret_token.clone();
    let raced_file = canonical.clone();
    register_before_check(&file, move || {
        std::fs::write(
            &raced_file,
            format!("pub fn alpha() {{\n    let needle_two = \"{secret_for_hook}\";\n}}\n"),
        )
        .expect("race write");
    });
    let r3 = crate::local_search::execute_local_search(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        &q2,
        &paths,
        &security,
        &NeverCancel,
        None,
    )
    .expect("r3 ok");
    let row3 = r3.to_row().expect("row3");
    assert!(
        !row3.to_string().contains(&secret_token),
        "raced STAMPED_OUTLINES hit must never leak secret from fresh content: {row3}"
    );
}
