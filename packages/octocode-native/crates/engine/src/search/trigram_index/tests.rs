use super::*;

fn dummy_stamp(size: u64, mtime: u64) -> SourceStamp {
    SourceStamp {
        size,
        modified_ns: mtime,
        changed_ns: mtime,
        inode: 42,
    }
}

#[test]
fn sorted_and_bloom_filters_never_falsely_reject_present_trigrams_and_invalidate_on_stamp() {
    for len in [256usize, 8192, 65536] {
        let mut content = format!("pub const SCAN_TIME_BUDGET_{len}: usize = 1;\n");
        while content.len() < len {
            content.push_str("fn filler_line_alpha_beta_gamma() { let value = 12345; }\n");
        }
        let path_buf = std::path::PathBuf::from(format!("/virtual/trigram_test_{len}.rs"));
        let stamp = dummy_stamp(content.len() as u64, 1_000_000);
        let digest = [0xabu8; 32];
        record_bytes(&path_buf, stamp, content.as_bytes(), Some(digest));

        let present_opts = TextSearchOptions {
            pattern: format!("scan_time_budget_{len}"),
            syntax: PatternSyntax::Literal,
            case: CaseRule::Insensitive,
            ..TextSearchOptions::default()
        };
        let present_q =
            TrigramQuery::for_text_search(&present_opts, &present_opts.pattern, true, true)
                .expect("present query");
        assert!(
            !present_q.proven_absent(&path_buf, stamp),
            "present case-insensitive literal must never be proven absent (len={len})"
        );

        let absent_opts = TextSearchOptions {
            pattern: "UNSEEN_IDENTIFIER_XYZ_999".to_owned(),
            syntax: PatternSyntax::Literal,
            case: CaseRule::Sensitive,
            ..TextSearchOptions::default()
        };
        let absent_q =
            TrigramQuery::for_text_search(&absent_opts, &absent_opts.pattern, true, true)
                .expect("absent query");
        assert!(
            absent_q.proven_absent(&path_buf, stamp),
            "absent identifier should be rejected (len={len})"
        );

        let masked_opts = TextSearchOptions {
            count_masked: true,
            ..absent_opts.clone()
        };
        let masked_q =
            TrigramQuery::for_text_search(&masked_opts, &masked_opts.pattern, false, true)
                .expect("count_masked query when pattern avoids written text");
        assert!(
            !masked_q.proven_absent(&path_buf, stamp),
            "unjudged trigram entry must not skip when count_masked is required"
        );
        record_clean_judged(&path_buf, stamp, content.as_bytes());
        assert!(
            masked_q.proven_absent(&path_buf, stamp),
            "clean-judged trigram entry skips safely even when count_masked is true"
        );

        let anchor_q =
            TrigramQuery::for_anchor_groups(&[&["UNSEEN_IDENTIFIER_XYZ_999".to_owned()]])
                .expect("anchor query");
        assert_eq!(
            anchor_q.proven_absent_digest(&path_buf, stamp).as_deref(),
            Some("abababababababababababababababababababababababababababababababab")
        );

        let newer_stamp = dummy_stamp(content.len() as u64, 2_000_000);
        assert!(
            !absent_q.proven_absent(&path_buf, newer_stamp),
            "modified stamp must miss the trigram memo"
        );
    }
}

#[test]
fn kelvin_and_long_s_never_cause_false_negatives_in_unicode_files() {
    let unicode_source = "// unit: \u{212A}elvin and ma\u{017F}s measurement\n";
    let path = Path::new("/virtual/kelvin_long_s.rs");
    let stamp = dummy_stamp(unicode_source.len() as u64, 777);
    record_bytes(path, stamp, unicode_source.as_bytes(), None);

    for needle in ["kelvin", "KELVIN", "mass", "MASS"] {
        let opts = TextSearchOptions {
            pattern: needle.to_owned(),
            syntax: PatternSyntax::Literal,
            case: CaseRule::Insensitive,
            ..TextSearchOptions::default()
        };
        if let Some(q) = TrigramQuery::for_text_search(&opts, needle, true, true) {
            assert!(
                !q.proven_absent(path, stamp),
                "Unicode Kelvin/Long-S match '{needle}' must never be falsely rejected"
            );
        }
    }
}

#[test]
fn short_branch_in_alternation_disables_trigram_clause() {
    let opts = TextSearchOptions {
        pattern: "(?:ab)|(?:SCAN_TIME_BUDGET)".to_owned(),
        syntax: PatternSyntax::Regex,
        case: CaseRule::Sensitive,
        ..TextSearchOptions::default()
    };
    assert!(
        TrigramQuery::for_text_search(&opts, &opts.pattern, true, true).is_none(),
        "a 2-byte alternation branch cannot be filtered by trigrams"
    );

    let multi_opts = TextSearchOptions {
        pattern: "(?:SCAN_TIME_BUDGET)|(?:MAX_OPEN_DOCUMENTS)".to_owned(),
        syntax: PatternSyntax::Regex,
        case: CaseRule::Sensitive,
        ..TextSearchOptions::default()
    };
    assert!(
        TrigramQuery::for_text_search(&multi_opts, &multi_opts.pattern, true, true).is_some(),
        "all >=3-byte alternation branches produce a valid trigram clause"
    );
}

#[test]
fn bloom16k_indexes_multimegabyte_files_and_directory_shard_codec_roundtrips() {
    let mut big = String::with_capacity(620_000);
    big.push_str("pub fn rare_identifier_qz9_entry() -> usize { 42 }\n");
    let mut lines_expected = 1usize;
    while big.len() < 600_000 {
        big.push_str("fn module_line_common_implementation_value() { let count = 10; }\n");
        lines_expected += 1;
    }
    let dir = Path::new("/virtual/shard_dir");
    let path_buf = dir.join("large_module.rs");
    let stamp = dummy_stamp(big.len() as u64, 9_999_000);
    record_clean_judged(&path_buf, stamp, big.as_bytes());

    assert_eq!(
        known_line_count(&path_buf, stamp, None),
        Some(lines_expected)
    );

    let present_opts = TextSearchOptions {
        pattern: "rare_identifier_qz9_entry".to_owned(),
        syntax: PatternSyntax::Literal,
        case: CaseRule::Sensitive,
        count_masked: true,
        ..TextSearchOptions::default()
    };
    let present_q =
        TrigramQuery::for_text_search(&present_opts, &present_opts.pattern, false, true)
            .expect("present query");
    assert!(!present_q.proven_absent(&path_buf, stamp));

    let absent_opts = TextSearchOptions {
        pattern: "nonexistent_zx8_token_xyz".to_owned(),
        syntax: PatternSyntax::Literal,
        case: CaseRule::Sensitive,
        count_masked: true,
        ..TextSearchOptions::default()
    };
    let absent_q = TrigramQuery::for_text_search(&absent_opts, &absent_opts.pattern, false, true)
        .expect("absent query");
    assert!(absent_q.proven_absent(&path_buf, stamp));

    let entries = vec![
        PersistedFileIndex {
            file_name: "small.rs".into(),
            stamp: dummy_stamp(64, 1),
            ascii_only: true,
            judged_masked: Some(0),
            line_count: Some(3),
            sha256: Some([0x11; 32]),
            filter: PersistedFilter::Sorted(vec![10, 20, 30].into_boxed_slice()),
        },
        PersistedFileIndex {
            file_name: "large.rs".into(),
            stamp: dummy_stamp(800_000, 2),
            ascii_only: false,
            judged_masked: Some(4),
            line_count: Some(12_345),
            sha256: None,
            filter: PersistedFilter::Bloom16K(Box::new([0xA5A5_5A5A_u64; 2048])),
        },
    ];
    let encoded = encode_directory_shard(&entries);
    let decoded = decode_directory_shard(&encoded).expect("valid shard");
    assert_eq!(decoded, entries);
}
