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

/// A store that keeps every record it is handed.
#[derive(Debug, Default)]
struct RecordingStore {
    recorded: std::sync::Mutex<Vec<PersistedFileIndex>>,
    /// A read of every file redacts some of it.
    redacts: bool,
    judged: std::sync::atomic::AtomicUsize,
}

impl IndexPersistence for RecordingStore {
    fn ensure_directory_loaded(&self, _parent_dir: &Path) {}

    fn record_file(&self, _path: &Path, entry: PersistedFileIndex) {
        self.recorded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(entry);
    }

    fn flush(&self) {}

    fn serves_unchanged(&self, _path: &Path, _bytes: &[u8]) -> bool {
        self.judged
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        !self.redacts
    }
}

impl RecordingStore {
    fn recorded(&self) -> Vec<PersistedFileIndex> {
        self.recorded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// Whether the memo's entry for `(path, stamp)` was judged with `masked`
/// spans and its filter may hold every trigram of `word`.
fn memo_entry(path: &Path, stamp: SourceStamp, word: &str) -> Option<(Option<u32>, bool)> {
    let query = TrigramQuery::for_anchor_groups(&[&[word.to_owned()]])?;
    with_path_key(path, |key| {
        let hit = TRIGRAMS.get(key)?;
        (hit.value.stamp == stamp).then(|| (hit.value.judged_masked, hit.value.admits(&query)))
    })
    .flatten()
}

/// An unjudged record of a version the memo holds judged leaves that entry
/// as it is: its filter is of the text the judge served, so raw bytes never
/// replace it, and never reach a store under its judgment.
#[test]
fn an_unjudged_record_never_replaces_a_judged_entry_of_the_same_version() {
    let raw = b"key = SECRETVALUEQZX\n";
    let served = b"key = [REDACTED]\n";
    let path = std::path::PathBuf::from("/virtual/judged_then_raw.env");
    let stamp = dummy_stamp(raw.len() as u64, 3_000_001);
    record_served_judged_with(&path, stamp, served, 1, Some(1), None);
    assert_eq!(
        memo_entry(&path, stamp, "secretvalueqzx"),
        Some((Some(1), false))
    );

    let store = RecordingStore::default();
    record_bytes_with(&path, stamp, raw, Some([7; 32]), Some(&store));
    assert_eq!(store.recorded(), Vec::new(), "raw bytes reach no store");
    assert_eq!(
        memo_entry(&path, stamp, "secretvalueqzx"),
        Some((Some(1), false)),
        "the served filter stays"
    );
}

/// A filter of served text speaks for that text alone: an anchor search
/// over raw bytes (`structureSearch`) never takes it as proof that a word the raw
/// bytes hold is absent, even when the entry carries the raw bytes' digest.
#[test]
fn a_served_filter_never_proves_a_word_of_the_raw_bytes_absent() {
    let raw = b"key = SECRETVALUEQZX\n";
    let served = b"key = [REDACTED]\n";
    let path = std::path::PathBuf::from("/virtual/raw_then_judged.env");
    let stamp = dummy_stamp(raw.len() as u64, 3_000_002);
    record_bytes(&path, stamp, raw, Some([9; 32]));
    record_served_judged_with(&path, stamp, served, 1, Some(1), None);
    let raw_word =
        TrigramQuery::for_anchor_groups(&[&["SECRETVALUEQZX".to_owned()]]).expect("anchor query");
    assert_eq!(raw_word.proven_absent_digest(&path, stamp), None);
    let absent = TrigramQuery::for_anchor_groups(&[&["UNSEEN_IDENTIFIER_QQ".to_owned()]])
        .expect("anchor query");
    assert_eq!(
        absent.proven_absent_digest(&path, stamp),
        None,
        "a served filter proves nothing of the raw bytes"
    );
}

/// Bytes no judge has read reach a store only when it finds a read shows
/// them as they are, recorded as judged clean; bytes it would show redacted
/// stay in this process's memo, which still proves a miss.
#[test]
fn unjudged_bytes_persist_only_when_the_store_finds_them_shown_as_they_are() {
    let text = b"let token = \"hunter2hunter2\";\n";
    for redacts in [false, true] {
        let path = std::path::PathBuf::from(format!("/virtual/store_judged_{redacts}.rs"));
        let stamp = dummy_stamp(text.len() as u64, 3_000_003);
        let store = RecordingStore {
            redacts,
            ..RecordingStore::default()
        };
        record_bytes_with(&path, stamp, text, Some([4; 32]), Some(&store));
        assert_eq!(store.judged.load(std::sync::atomic::Ordering::Relaxed), 1);
        let kept: Vec<_> = store
            .recorded()
            .into_iter()
            .map(|entry| entry.judged_masked)
            .collect();
        assert_eq!(kept, if redacts { vec![] } else { vec![Some(0)] });
        let absent = TrigramQuery::for_anchor_groups(&[&["UNSEEN_IDENTIFIER_QR".to_owned()]])
            .expect("anchor query");
        assert!(
            absent.proven_absent_digest(&path, stamp).is_some(),
            "the memo proves a miss either way (redacts: {redacts})"
        );
    }
}

fn counting_query(pattern: &str) -> TrigramQuery {
    let opts = TextSearchOptions {
        pattern: pattern.to_owned(),
        syntax: PatternSyntax::Literal,
        case: CaseRule::Sensitive,
        count_masked: true,
        ..TextSearchOptions::default()
    };
    TrigramQuery::for_text_search(&opts, &opts.pattern, false, true).expect("trigram query")
}

/// A hydrated entry keeps its judged span count, so a cold process proves a
/// miss and reports the exact masked count without reading the file; any
/// edit of the file invalidates it at once, and an entry no judge has read
/// never answers a count-masked query.
#[test]
fn hydrated_judged_entries_reuse_their_masked_count_until_the_file_changes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let judged = dir.path().join("judged.rs");
    let unjudged = dir.path().join("unjudged.rs");
    std::fs::write(&judged, "let a = 1;\n").expect("write");
    std::fs::write(&unjudged, "let b = 2;\n").expect("write");
    let stamp_of = |path: &Path| {
        let meta = std::fs::symlink_metadata(path).expect("lstat");
        SourceStamp::of(&meta).expect("stamp")
    };
    let entry = |name: &str, path: &Path, masked: Option<u32>| PersistedFileIndex {
        file_name: name.to_owned(),
        stamp: stamp_of(path),
        ascii_only: true,
        judged_masked: masked,
        line_count: Some(1),
        sha256: None,
        filter: PersistedFilter::Sorted(Vec::new().into_boxed_slice()),
    };
    hydrate_directory_entries(
        dir.path(),
        vec![
            entry("judged.rs", &judged, Some(3)),
            entry("unjudged.rs", &unjudged, None),
        ],
    );
    let query = counting_query("needle_token_zq");
    let stamp = stamp_of(&judged);
    assert_eq!(
        query.proven_absent_stat_or_known(&judged, None, None),
        Some((stamp.size, stamp, 3)),
        "the hydrated count is served without a read"
    );
    assert_eq!(
        query.proven_absent_stat_or_known(&unjudged, None, None),
        None,
        "an unjudged entry cannot report masked spans"
    );
    std::fs::write(&judged, "let a = 1; // needle_token_zq\n").expect("edit in place");
    assert_eq!(
        query.proven_absent_stat_or_known(&judged, None, None),
        None,
        "an edited file is never taken as absent"
    );
    evict_path(&judged);
    evict_path(&unjudged);
}

/// Bytes recorded for a `(path, stamp)` the memo already holds are not
/// indexed again: the entry's filter stays the first one.
#[test]
fn an_already_indexed_path_and_stamp_is_not_indexed_again() {
    let first = b"aaaa needle_idx\n";
    let second = b"bbbb zzzzzz_qqq\n";
    assert_eq!(first.len(), second.len());
    let path = std::path::PathBuf::from("/virtual/no_reindex.rs");
    let stamp = dummy_stamp(first.len() as u64, 3_000_010);
    record_bytes(&path, stamp, first, Some([1; 32]));
    assert!(has_entry(&path, stamp, false));
    record_bytes(&path, stamp, second, Some([1; 32]));
    assert_eq!(
        memo_entry(&path, stamp, "needle_idx").map(|(_, admits)| admits),
        Some(true)
    );
    assert_eq!(
        memo_entry(&path, stamp, "zzzzzz_qqq").map(|(_, admits)| admits),
        Some(false)
    );
    evict_path(&path);
}

#[test]
fn dir_summary_rejects_whole_directory_and_never_false_negatives_on_in_place_edit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file_a = dir.path().join("alpha.rs");
    let file_b = dir.path().join("beta.rs");
    let bytes_a = b"pub fn alpha_work() -> usize { 1 }\n";
    let bytes_b = b"pub fn beta_work() -> usize { 2 }\n";
    std::fs::write(&file_a, bytes_a).expect("write a");
    std::fs::write(&file_b, bytes_b).expect("write b");

    let stamp_a =
        SourceStamp::of(&std::fs::symlink_metadata(&file_a).expect("meta a")).expect("stamp a");
    let stamp_b =
        SourceStamp::of(&std::fs::symlink_metadata(&file_b).expect("meta b")).expect("stamp b");
    let store = RecordingStore::default();
    record_clean_judged_with(
        &file_a,
        stamp_a,
        &crate::digest::LazyDigest::new(bytes_a),
        Some(&store),
    );
    record_clean_judged_with(
        &file_b,
        stamp_b,
        &crate::digest::LazyDigest::new(bytes_b),
        Some(&store),
    );
    evict_path(&file_a);
    evict_path(&file_b);
    hydrate_directory_entries(dir.path(), store.recorded());

    let opts = TextSearchOptions {
        pattern: "SnapshotReaderUniqueNeedle".to_owned(),
        syntax: PatternSyntax::Literal,
        count_masked: true,
        ..TextSearchOptions::default()
    };
    let query =
        TrigramQuery::for_text_search(&opts, &opts.pattern, true, true).expect("trigram query");

    // Both files are rejected via the directory union Bloom + stamp check.
    assert_eq!(
        query.proven_absent_stat_or_known(&file_a, Some(stamp_a), None),
        Some((bytes_a.len() as u64, stamp_a, 0))
    );
    assert_eq!(
        query.proven_absent_stat_or_known(&file_b, Some(stamp_b), None),
        Some((bytes_b.len() as u64, stamp_b, 0))
    );

    // Edit beta.rs in-place to introduce the needle (changing size/stamp):
    // proven_absent_stat_or_known MUST return None (zero false negatives).
    let edited_b = b"pub fn beta_work() { let _ = SnapshotReaderUniqueNeedle; }\n";
    std::fs::write(&file_b, edited_b).expect("rewrite b");
    let new_stamp_b =
        SourceStamp::of(&std::fs::symlink_metadata(&file_b).expect("meta b2")).expect("stamp b2");
    assert_ne!(stamp_b, new_stamp_b);
    assert_eq!(query.proven_absent_stat_or_known(&file_b, None, None), None);

    // Re-indexing beta.rs updates the directory union Bloom so alpha.rs still
    // rejects cleanly via per-file fallback while beta.rs is never falsely rejected.
    record_clean_judged(&file_b, new_stamp_b, edited_b);
    let query2 =
        TrigramQuery::for_text_search(&opts, &opts.pattern, true, true).expect("trigram query 2");
    assert_eq!(
        query2.proven_absent_stat_or_known(&file_b, Some(new_stamp_b), None),
        None
    );
    assert_eq!(
        query2.proven_absent_stat_or_known(&file_a, Some(stamp_a), None),
        Some((bytes_a.len() as u64, stamp_a, 0))
    );

    evict_path(&file_a);
    evict_path(&file_b);
}

/// What [`each_trigram`] rolls through: each byte the trigram fold keeps
/// has its high bit clear, each it leaves out is [`LEFT_OUT`]'s marker.
#[test]
fn the_fold_marks_every_left_out_byte_by_its_high_bit() {
    for (byte, folded) in FOLD_LUT.iter().enumerate() {
        let kept = u32::from(*folded) & LEFT_OUT == 0;
        assert!(
            kept || *folded == 0xFF,
            "{byte:#04x} folds to {folded:#04x}"
        );
        assert_eq!(
            kept,
            byte < 0x80 && byte != usize::from(b'\r') && byte != usize::from(b'\n'),
            "{byte:#04x}"
        );
    }
}

/// [`each_trigram`] finds, in order, the trigram of every window of three
/// bytes that holds no left-out byte, as each window folded on its own
/// gives it: whatever bytes, line ends and lengths the text has.
#[test]
fn each_trigram_is_every_window_folded_on_its_own() {
    let windowed = |bytes: &[u8]| {
        bytes
            .windows(3)
            .filter_map(|window| {
                let [first, second, third] =
                    [window[0], window[1], window[2]].map(|byte| FOLD_LUT[usize::from(byte)]);
                (first != 0xFF && second != 0xFF && third != 0xFF)
                    .then(|| u32::from(first) << 16 | u32::from(second) << 8 | u32::from(third))
            })
            .collect::<Vec<_>>()
    };
    let every_byte = (0..=255u8).collect::<Vec<_>>();
    let mut texts: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"a".to_vec(),
        b"ab".to_vec(),
        b"abc".to_vec(),
        b"Fn Main\r\n{ x\n}\n".to_vec(),
        "naïve café ünï".as_bytes().to_vec(),
        every_byte.clone(),
        every_byte.iter().rev().copied().collect(),
    ];
    // Every byte between kept ones, at each place a window holds it.
    for byte in every_byte {
        for at in 0..5 {
            let mut text = b"aBcDe".to_vec();
            text.insert(at, byte);
            texts.push(text);
        }
    }
    for text in texts {
        let mut rolled = Vec::new();
        each_trigram(&text, |trigram| rolled.push(trigram));
        assert_eq!(rolled, windowed(&text), "{text:?}");
    }
}

#[test]
fn a_clean_record_takes_the_digest_its_judge_already_took() {
    let content = "pub fn judged_once() -> u8 { 1 }\n";
    let path = std::path::PathBuf::from("/virtual/trigram_judged_once.rs");
    let stamp = dummy_stamp(content.len() as u64, 7_000_000);
    let read = crate::digest::LazyDigest::new(content.as_bytes());
    // The judge reads the text decoded in place, its final line break
    // joined away, and takes its digest from the read.
    let text = content.strip_suffix('\n').expect("final line break");
    assert_eq!(
        read.of(text.as_bytes()),
        Some(crate::digest::sha256_digest(text.as_bytes()))
    );
    let before = crate::digest::hashed_bytes();
    record_clean_judged_with(&path, stamp, &read, None);
    assert_eq!(crate::digest::hashed_bytes() - before, 0);
    let absent = TrigramQuery::for_anchor_groups(&[&["NOT_IN_THIS_FILE_QQQ".to_owned()]])
        .expect("anchor query");
    assert_eq!(
        absent.proven_absent_digest(&path, stamp),
        Some(hex::encode(crate::digest::sha256_digest(
            content.as_bytes()
        )))
    );
}

#[test]
fn case_insensitive_class_intersection_bails_out_to_full_scan_with_zero_false_negatives() {
    let content = "axyz\n";
    let path = std::path::PathBuf::from("/virtual/class_intersection_case_i.rs");
    let stamp = dummy_stamp(content.len() as u64, 8_000_001);
    record_bytes(&path, stamp, content.as_bytes(), None);

    // Under `(?i)` / CaseRule::Insensitive, `[a-z&&[A-Z]]` matches `a`/`A` in
    // ripgrep/regex-syntax, whereas HIR literal extraction can fold it away.
    // Must bail out to full scan (`None`) so `"axyz"` is never falsely rejected.
    let opts = TextSearchOptions {
        pattern: "([a-z&&[A-Z]]xyz|abc)".to_owned(),
        syntax: PatternSyntax::Regex,
        case: CaseRule::Insensitive,
        ..TextSearchOptions::default()
    };
    assert!(
        TrigramQuery::for_text_search(&opts, &opts.pattern, true, true).is_none(),
        "case-insensitive ClassSet::BinaryOp must disable trigram pre-filtering"
    );

    let inline_flag = TextSearchOptions {
        pattern: "(?i)([a-z&&[A-Z]]xyz|abc)".to_owned(),
        syntax: PatternSyntax::Regex,
        case: CaseRule::Sensitive,
        ..TextSearchOptions::default()
    };
    assert!(
        TrigramQuery::for_text_search(&inline_flag, &inline_flag.pattern, true, true).is_none(),
        "inline (?i) with ClassSet::BinaryOp must disable trigram pre-filtering"
    );
}

#[test]
fn hir_and_pcre2_trigram_extraction_captures_inner_literals_and_has_zero_false_negatives() {
    use grep_matcher::Matcher as _;

    // 1. Inner literals, word boundaries (-w), and conservative PCRE2 literals build non-empty queries.
    let inner = TextSearchOptions {
        pattern: r"fn\s+authenticate_session\(".to_owned(),
        syntax: PatternSyntax::Regex,
        case: CaseRule::Sensitive,
        ..TextSearchOptions::default()
    };
    assert!(TrigramQuery::for_text_search(&inner, &inner.pattern, true, true).is_some());

    let word_bound = TextSearchOptions {
        pattern: "authenticate_session".to_owned(),
        syntax: PatternSyntax::Regex,
        case: CaseRule::Sensitive,
        whole_word: Some(true),
        ..TextSearchOptions::default()
    };
    assert!(TrigramQuery::for_text_search(&word_bound, &word_bound.pattern, true, true).is_some());

    let pcre = TextSearchOptions {
        pattern: r"(?<=fn\s)authenticate_session(?!_mock)".to_owned(),
        syntax: PatternSyntax::Pcre2,
        case: CaseRule::Sensitive,
        ..TextSearchOptions::default()
    };
    assert!(TrigramQuery::for_text_search(&pcre, &pcre.pattern, true, true).is_some());

    // Negative lookahead / optional quantifier must NOT require optional or negated text.
    let opt_pcre = TextSearchOptions {
        pattern: r"(?:authenticate_session)?(?!forbidden_tok)".to_owned(),
        syntax: PatternSyntax::Pcre2,
        case: CaseRule::Sensitive,
        ..TextSearchOptions::default()
    };
    assert!(
        TrigramQuery::for_text_search(&opt_pcre, &opt_pcre.pattern, true, true).is_none(),
        "optional and negative-lookaround PCRE2 branches must not require trigrams"
    );

    // 2. Differential corpus test: for every (pattern, corpus), if the real
    //    grep-regex / grep-pcre2 matcher finds a hit, TrigramQuery MUST NEVER
    //    report proven_absent == true.
    let corpus = [
        "pub fn authenticate_session(tok: &str) -> bool { true }\n",
        "fn authenticate_session_mock() {}\n",
        "let foo = 123; let bar_baz = 456;\n",
        "ALPHA_BETA_GAMMA\nalpha_beta_gamma\n",
        "prefix middle_token suffix\n",
        "aXbXc\naxyz\nabc\n",
        "nothing matches here at all\n",
    ];
    let rust_patterns = [
        (r"fn\s+authenticate_session\(", CaseRule::Sensitive, false),
        (r"foo.*bar_baz", CaseRule::Sensitive, false),
        (r"(alpha_beta|middle_token)", CaseRule::Insensitive, false),
        (r"(?:foo|bar_baz)+", CaseRule::Sensitive, false),
        (r"authenticate_session", CaseRule::Sensitive, true),
        (r"(?i)([a-z&&[A-Z]]xyz|abc)", CaseRule::Sensitive, false),
        (
            r"prefix.*(?:middle_token|other_token)",
            CaseRule::Sensitive,
            false,
        ),
        (r"(optional_lit)?middle_token", CaseRule::Sensitive, false),
    ];
    for (idx, text) in corpus.iter().enumerate() {
        let path = std::path::PathBuf::from(format!("/virtual/diff_corpus_{idx}.rs"));
        let stamp = dummy_stamp(text.len() as u64, 8_100_000 + idx as u64);
        record_bytes(&path, stamp, text.as_bytes(), None);
        for &(pat, case, word) in &rust_patterns {
            let opts = TextSearchOptions {
                pattern: pat.to_owned(),
                syntax: PatternSyntax::Regex,
                case,
                whole_word: word.then_some(true),
                ..TextSearchOptions::default()
            };
            let mut builder = grep_regex::RegexMatcherBuilder::new();
            builder.case_insensitive(matches!(case, CaseRule::Insensitive));
            builder.word(word);
            let matcher = builder.build(pat).expect("valid rust regex");
            let matched = matcher.is_match(text.as_bytes()).expect("match");
            if let Some(q) = TrigramQuery::for_text_search(&opts, pat, true, true)
                && matched
            {
                assert!(
                    !q.proven_absent(&path, stamp),
                    "FALSE NEGATIVE: Rust pattern `{pat}` (case={case:?}, word={word}) matched corpus[{idx}] but trigram rejected it"
                );
            }
        }
        let pcre_patterns = [
            (
                r"(?<=fn\s)authenticate_session(?!_mock)",
                CaseRule::Sensitive,
            ),
            (r"(?i)alpha_beta(?!_never)", CaseRule::Sensitive),
            (r"(?:middle_token|bar_baz)", CaseRule::Sensitive),
            (r"prefix\s+middle_token", CaseRule::Insensitive),
        ];
        for &(pat, case) in &pcre_patterns {
            let opts = TextSearchOptions {
                pattern: pat.to_owned(),
                syntax: PatternSyntax::Pcre2,
                case,
                ..TextSearchOptions::default()
            };
            let mut builder = crate::search::pcre2_native::Pcre2MatcherBuilder::new();
            builder.caseless(matches!(case, CaseRule::Insensitive));
            let matcher = builder.build(pat).expect("valid pcre2");
            let matched = matcher.is_match(text.as_bytes()).expect("pcre match");
            if let Some(q) = TrigramQuery::for_text_search(&opts, pat, true, true)
                && matched
            {
                assert!(
                    !q.proven_absent(&path, stamp),
                    "FALSE NEGATIVE: PCRE2 pattern `{pat}` matched corpus[{idx}] but trigram rejected it"
                );
            }
        }
    }
}

#[test]
fn adaptive_bloom_sizing_and_merged_pack_codec_roundtrip() {
    // Small unique trigram count -> Sorted.
    let small = "let x = 1; let y = 2;\n";
    assert!(matches!(build_filter(small.as_bytes()), Filter::Sorted(_)));

    // Medium unique trigram count (~400 unique) -> Bloom1K.
    let mut medium = String::new();
    for i in 0..200 {
        medium.push_str(&format!("id_{i:03}_aa "));
    }
    assert!(matches!(
        build_filter(medium.as_bytes()),
        Filter::Bloom1K(_)
    ));

    // Larger unique trigram count (~2500 unique) -> Bloom4K.
    let mut large = String::new();
    for i in 0..1600 {
        let a = (b'a' + (i % 26) as u8) as char;
        let b = (b'a' + ((i / 26) % 26) as u8) as char;
        let c = (b'0' + ((i / 676) % 10) as u8) as char;
        large.push_str(&format!("{a}{b}{c}_{i:04} "));
    }
    assert!(matches!(
        build_filter(large.as_bytes()),
        Filter::Bloom4K(_) | Filter::Bloom16K(_)
    ));

    // Zero-clone merged pack codec matches encode_subtree_pack byte-for-byte after hydration.
    use std::path::PathBuf;
    let dir_a = SubtreeDirEntries {
        dir: PathBuf::from("/virtual/pack_a"),
        entries: vec![PersistedFileIndex {
            file_name: "a.rs".into(),
            stamp: dummy_stamp(10, 1),
            ascii_only: true,
            judged_masked: Some(0),
            line_count: Some(1),
            sha256: Some([0x11; 32]),
            filter: PersistedFilter::Sorted(vec![100, 200].into_boxed_slice()),
        }],
    };
    let dir_b = SubtreeDirEntries {
        dir: PathBuf::from("/virtual/pack_b"),
        entries: vec![PersistedFileIndex {
            file_name: "b.rs".into(),
            stamp: dummy_stamp(20, 2),
            ascii_only: true,
            judged_masked: Some(0),
            line_count: Some(2),
            sha256: None,
            filter: PersistedFilter::Bloom1K(Box::new([0x55; 128])),
        }],
    };
    let existing = encode_subtree_pack(&[dir_a.clone(), dir_b.clone()]).expect("existing pack");
    let existing_view = PackView::parse(&existing).expect("existing view");
    let updated_a = PersistedFileIndex {
        file_name: "a.rs".into(),
        stamp: dummy_stamp(30, 3),
        ascii_only: true,
        judged_masked: Some(0),
        line_count: Some(3),
        sha256: Some([0x22; 32]),
        filter: PersistedFilter::Sorted(vec![300].into_boxed_slice()),
    };
    let mut dirty = std::collections::BTreeMap::new();
    let mut dir_updates = std::collections::BTreeMap::new();
    dir_updates.insert("a.rs".to_owned(), updated_a.clone());
    dirty.insert(PathBuf::from("/virtual/pack_a"), dir_updates);
    let merged = encode_merged_subtree_pack(Some(&existing_view), &dirty).expect("merged pack");
    let decoded = decode_subtree_pack(&merged).expect("merged pack must have valid CRC and layout");
    assert_eq!(decoded.len(), 2);
    let by_dir: std::collections::HashMap<_, _> =
        decoded.into_iter().map(|d| (d.dir, d.entries)).collect();
    assert_eq!(by_dir[&PathBuf::from("/virtual/pack_a")], vec![updated_a]);
    assert_eq!(by_dir[&PathBuf::from("/virtual/pack_b")], dir_b.entries);
}

#[test]
fn sparse_directory_hydration_uses_compact_bloom1k_and_rejects_absent_query() {
    use std::path::PathBuf;

    let dir = PathBuf::from("/virtual/sparse_pack_dir_901");
    let pack = encode_subtree_pack(&[SubtreeDirEntries {
        dir: dir.clone(),
        entries: vec![
            PersistedFileIndex {
                file_name: "one.rs".into(),
                stamp: dummy_stamp(24, 9_100_001),
                ascii_only: true,
                judged_masked: Some(0),
                line_count: Some(1),
                sha256: Some([0x33; 32]),
                filter: PersistedFilter::from(&build_filter(b"fn alpha_sparse_one() {}\n")),
            },
            PersistedFileIndex {
                file_name: "two.rs".into(),
                stamp: dummy_stamp(24, 9_100_002),
                ascii_only: true,
                judged_masked: Some(0),
                line_count: Some(1),
                sha256: Some([0x44; 32]),
                filter: PersistedFilter::from(&build_filter(b"fn brava_sparse_two() {}\n")),
            },
        ],
    }])
    .expect("encode sparse pack");

    assert!(hydrate_subtree_pack(&pack));
    let summary = DIR_SUMMARIES
        .get("/virtual/sparse_pack_dir_901")
        .expect("dir summary populated");
    assert!(
        matches!(summary.value.union_bloom, dir_summary::DirBloom::Bloom1K(_)),
        "sparse Sorted-only directory must hydrate into Bloom1K without 16 KiB bloom"
    );

    let absent_q = TrigramQuery::for_text_search(
        &TextSearchOptions {
            pattern: "completely_missing_token_xyz".to_owned(),
            syntax: PatternSyntax::Literal,
            case: CaseRule::Sensitive,
            ..TextSearchOptions::default()
        },
        "completely_missing_token_xyz",
        true,
        true,
    )
    .expect("query");
    assert!(
        !summary.value.admits(&absent_q),
        "sparse dir summary must reject absent literal"
    );

    let present_q = TrigramQuery::for_text_search(
        &TextSearchOptions {
            pattern: "alpha_sparse_one".to_owned(),
            syntax: PatternSyntax::Literal,
            case: CaseRule::Sensitive,
            ..TextSearchOptions::default()
        },
        "alpha_sparse_one",
        true,
        true,
    )
    .expect("query");
    assert!(
        summary.value.admits(&present_q),
        "sparse dir summary must admit present literal"
    );
}

#[test]
fn memory_clear_invalidates_thread_local_dir_eval_and_store_load_caches() {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Debug)]
    struct CountingStore {
        id: u64,
        loads: AtomicUsize,
    }
    impl IndexPersistence for CountingStore {
        fn ensure_directory_loaded(&self, _parent_dir: &Path) {
            self.loads.fetch_add(1, Ordering::Relaxed);
        }
        fn record_file(&self, _path: &Path, _entry: PersistedFileIndex) {}
        fn flush(&self) {}
        fn serves_unchanged(&self, _path: &Path, _bytes: &[u8]) -> bool {
            true
        }
        fn store_id(&self) -> u64 {
            self.id
        }
    }

    // Isolate both invalidation counters. Other tests hydrate unrelated
    // directories concurrently and must retain their per-file entries.
    let budget = octocode_io::memo::MemoryBudget::new(|| crate::memory::DEFAULT_MEMORY_BUDGET);
    let epoch = || dir_summary::CacheEpoch {
        directory: 1,
        memory: budget.clear_epoch(),
    };
    let dir = PathBuf::from("/virtual/clear_epoch_invalidation_902");
    let file = dir.join("one.rs");
    let stamp = dummy_stamp(24, 9_200_001);
    let pack = encode_subtree_pack(&[SubtreeDirEntries {
        dir: dir.clone(),
        entries: vec![PersistedFileIndex {
            file_name: "one.rs".into(),
            stamp,
            ascii_only: true,
            judged_masked: Some(0),
            line_count: Some(1),
            sha256: Some([0x55; 32]),
            filter: PersistedFilter::from(&build_filter(b"fn alpha_clear_epoch_probe() {}\n")),
        }],
    }])
    .expect("encode pack");

    assert!(hydrate_subtree_pack(&pack));
    let absent_q = TrigramQuery::for_text_search(
        &TextSearchOptions {
            pattern: "definitely_not_present_token_902".to_owned(),
            syntax: PatternSyntax::Literal,
            case: CaseRule::Sensitive,
            ..TextSearchOptions::default()
        },
        "definitely_not_present_token_902",
        true,
        true,
    )
    .expect("query");
    assert!(
        dir_summary::proven_absent_at(&absent_q, &file, epoch).is_some(),
        "warm DIR_SUMMARIES hit should populate LAST_DIR_EVAL"
    );

    let store = CountingStore {
        id: 90_201,
        loads: AtomicUsize::new(0),
    };
    // query_id == 0 must never cache in LAST_STORE_DIR.
    dir_summary::ensure_dir_loaded_at(0, &dir, &store, epoch);
    dir_summary::ensure_dir_loaded_at(0, &dir, &store, epoch);
    assert_eq!(store.loads.load(Ordering::Relaxed), 2);

    // Non-zero query_id deduplicates within one MEMORY epoch.
    dir_summary::ensure_dir_loaded_at(absent_q.query_id, &dir, &store, epoch);
    dir_summary::ensure_dir_loaded_at(absent_q.query_id, &dir, &store, epoch);
    assert_eq!(store.loads.load(Ordering::Relaxed), 3);

    // Drop only our summary. Clearing the local budget must invalidate
    // both worker entries even without a change to the directory epoch.
    DIR_SUMMARIES.remove(dir.to_str().expect("directory key"));
    budget.clear();
    assert!(
        dir_summary::proven_absent_at(&absent_q, &file, epoch).is_none(),
        "LAST_DIR_EVAL must invalidate after MEMORY.clear()"
    );
    dir_summary::ensure_dir_loaded_at(absent_q.query_id, &dir, &store, epoch);
    assert_eq!(
        store.loads.load(Ordering::Relaxed),
        4,
        "LAST_STORE_DIR must invalidate after MEMORY.clear()"
    );
}
