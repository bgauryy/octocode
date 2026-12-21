use super::*;
use octocode_engine::types::{SearchedSource, TextSearchFile, TextSearchMatch, TextSearchStats};

fn scan() -> (Vec<TextSearchFile>, TextSearchStats) {
    let hit = |line: u32, value: &str| TextSearchMatch {
        deferred: None,
        line,
        first_line: line,
        last_line: None,
        column: 3,
        byte_offset: 3,
        match_len: 1,
        value: value.into(),
        value_digest: [line as u8; 32],
        rank: Some(1),
        window_start: None,
    };
    let files = vec![
        TextSearchFile {
            sort_time: None,
            term_counts: Vec::new(),
            path: "src/a.rs".into(),
            match_count: 2,
            counted: Default::default(),
            matches: vec![hit(1, "fn needle()"), hit(9, "needle();")],
            source: Some(SearchedSource {
                size: 120,
                modified: Some(std::time::SystemTime::UNIX_EPOCH),
                digest: [1; 32],
                lines: None,
            }),
        },
        TextSearchFile {
            sort_time: None,
            term_counts: Vec::new(),
            path: "src/b.rs".into(),
            match_count: 1,
            counted: Default::default(),
            matches: vec![hit(4, "needle")],
            source: None,
        },
    ];
    let stats = TextSearchStats {
        match_count: Some(3),
        matched_lines: Some(3),
        files_matched: Some(2),
        files_searched: Some(10),
        ..TextSearchStats::default()
    };
    (files, stats)
}

/// The snapshot binds every collected field of every row, each file's
/// source digest and the totals, and nothing else: a source's size and
/// time alone (its bytes unchanged) keep it. It is a snapshot of this build, which a
/// later call accepts as well formed.
#[test]
fn the_snapshot_binds_every_row_field_and_no_stamp() {
    let (files, stats) = scan();
    let base = fingerprint(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        "key",
        &files,
        &stats,
    );
    assert!(
        base.starts_with(&format!(
            "lexical-live-{}:",
            octocode_runtime_base::test_support::BUILD_IDENTITY
        )),
        "{base}"
    );
    assert_eq!(
        fingerprint(
            octocode_runtime_base::test_support::BUILD_IDENTITY,
            "key",
            &files,
            &stats
        ),
        base
    );
    let snapshot = serde_json::json!({"path": ".", "matchString": ["x"], "snapshot": base});
    let query: LocalSearchQuery = serde_json::from_value(snapshot).expect("query");
    assert!(malformed_snapshot(&query).is_none());

    type Edit = fn(&mut Vec<TextSearchFile>, &mut TextSearchStats);
    let bound: [(&str, Edit); 15] = [
        ("path", |f, _| f[0].path.push('x')),
        ("matchCount", |f, _| f[0].match_count += 1),
        ("line", |f, _| f[0].matches[0].line += 1),
        ("column", |f, _| f[0].matches[0].column += 1),
        ("byteOffset", |f, _| f[0].matches[0].byte_offset += 1),
        ("matchLen", |f, _| f[0].matches[0].match_len += 1),
        ("value", |f, _| f[0].matches[0].value.push('x')),
        ("valueDigest", |f, _| f[0].matches[0].value_digest[0] ^= 1),
        ("sourceDigest", |f, _| {
            if let Some(source) = &mut f[0].source {
                source.digest[0] ^= 1;
            }
        }),
        ("source", |f, _| {
            f[1].source = Some(SearchedSource {
                size: 0,
                modified: None,
                digest: [0; 32],
                lines: None,
            });
        }),
        ("rows", |f, _| {
            let row = f[0].matches.remove(1);
            f[1].matches.push(row);
        }),
        ("matchTotal", |_, s| s.match_count = Some(4)),
        ("filesScanned", |_, s| s.files_searched = Some(11)),
        ("capReason", |_, s| {
            s.cap_reasons = vec![octocode_engine::types::CapReason::MaxFileSize];
        }),
        ("firstError", |_, s| s.first_error = Some("denied".into())),
    ];
    for (field, edit) in bound {
        let (mut files, mut stats) = scan();
        edit(&mut files, &mut stats);
        assert_ne!(
            fingerprint(
                octocode_runtime_base::test_support::BUILD_IDENTITY,
                "key",
                &files,
                &stats
            ),
            base,
            "{field}"
        );
    }
    assert_ne!(
        fingerprint(
            octocode_runtime_base::test_support::BUILD_IDENTITY,
            "key2",
            &files,
            &stats
        ),
        base,
        "query key"
    );
    // Text boundaries cannot shift between fields.
    let (mut shifted, _) = scan();
    shifted[0].path = "src/a.r".into();
    shifted[0].matches[0].value = "sfn needle()".into();
    assert_ne!(
        fingerprint(
            octocode_runtime_base::test_support::BUILD_IDENTITY,
            "key",
            &shifted,
            &stats
        ),
        base
    );

    let (mut stamped, _) = scan();
    if let Some(source) = &mut stamped[0].source {
        source.size = 999;
        source.modified = None;
    }
    assert_eq!(
        fingerprint(
            octocode_runtime_base::test_support::BUILD_IDENTITY,
            "key",
            &stamped,
            &stats
        ),
        base,
        "stamps only"
    );
    // Rank derives from the bound value and source, so it is not bound.
    let (mut ranked, _) = scan();
    ranked[0].matches[0].rank = Some(3);
    assert_eq!(
        fingerprint(
            octocode_runtime_base::test_support::BUILD_IDENTITY,
            "key",
            &ranked,
            &stats
        ),
        base,
        "rank"
    );
    // An error count of zero is no error, as before.
    let mut zero = stats.clone();
    zero.error_count = Some(0);
    assert_eq!(
        fingerprint(
            octocode_runtime_base::test_support::BUILD_IDENTITY,
            "key",
            &files,
            &zero
        ),
        base
    );
}

fn refused(snapshot: &str) -> bool {
    let query: LocalSearchQuery = serde_json::from_value(
        serde_json::json!({"path": ".", "matchString": ["x"], "snapshot": snapshot}),
    )
    .expect("query");
    malformed_snapshot(&query).is_some()
}

/// Only a snapshot a search could have issued (`lexical-live-<hex build>:<64
/// lowercase hex>`, then for a walk's continuation `:` and where the page
/// before began) is well formed; anything else is input to correct, not a
/// stale cursor to restart.
#[test]
fn malformed_snapshot_accepts_only_the_issued_form() {
    let digest = "a1".repeat(32);
    assert!(!refused(&format!("{SNAPSHOT_SCHEME}0123abcd:{digest}")));
    assert!(!refused(&format!(
        "{SNAPSHOT_SCHEME}{}:{digest}",
        octocode_runtime_base::test_support::BUILD_IDENTITY
    )));
    for anchor in ["0.0", "12.40.", "12.40.6430/6631"] {
        assert!(!refused(&format!(
            "{SNAPSHOT_SCHEME}0123abcd:{digest}:{anchor}"
        )));
    }
    for anchor in ["", "x", "12", "12.4x", "1.2.zz", "1.2.6430//61", "1.2.6A"] {
        assert!(
            refused(&format!("{SNAPSHOT_SCHEME}0123abcd:{digest}:{anchor}")),
            "{anchor:?} must be refused"
        );
    }
    for junk in [
        "junk".to_string(),
        format!("0123abcd:{digest}"),
        format!("{SNAPSHOT_SCHEME}{digest}"),
        format!("{SNAPSHOT_SCHEME}:{digest}"),
        format!("{SNAPSHOT_SCHEME}xyz:{digest}"),
        format!("{SNAPSHOT_SCHEME}0123abcd:{}", &digest[1..]),
        format!("{SNAPSHOT_SCHEME}0123abcd:{}", digest.to_uppercase()),
        format!("{SNAPSHOT_SCHEME}0123abcd:{}g", &digest[1..]),
    ] {
        assert!(refused(&junk), "{junk:?} must be refused");
    }
}
