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
                count: None,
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
                count: None,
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
                    count: None,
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
                count: None,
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
        total_pages: 1,
        total_items: 16,
        offset: 0,
        length: 16,
        row_unit: "lines",
        out_of_range: false,
        merge_context: None,
        pages: None,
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
