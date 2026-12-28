/// Call keys never reach the output (`attach_calls` lists a related
/// call in `related[]` without its key), so a hint naming one points
/// at nothing.
const INTERNAL_KEYS: [&str; 3] = ["readFile", "viewFileCount", "listScope"];

/// Each lead the hint names is one the refusal offers, and only those,
/// without promising an optional tool.
#[test]
fn a_directory_hint_names_only_offered_actions() {
    for counted in [false, true] {
        for listed in [false, true] {
            let hint = super::directory_hint(counted, listed);
            assert_eq!(hint.contains("per-file counts"), counted, "{hint}");
            assert_eq!(
                hint.contains("split the scope by directory"),
                listed,
                "{hint}"
            );
            assert!(hint.contains("narrow path, -g or the pattern"), "{hint}");
            assert_eq!(
                crate::local_search::tests::agent_words::unsendable(&hint),
                Vec::<String>::new(),
                "{hint}"
            );
            for key in INTERNAL_KEYS {
                assert!(!hint.contains(key), "{hint}");
            }
        }
    }
}

/// A regex that hits the engine's matching limit in every file is the
/// caller's to correct: no other tool or scope answers it.
#[test]
fn a_matching_limit_in_every_file_asks_for_another_pattern() {
    let stats = octocode_engine::types::TextSearchStats {
        error_count: Some(2),
        pattern_error_count: Some(2),
        first_error: Some("a.txt: PCRE2: error matching: match limit exceeded".into()),
        ..Default::default()
    };
    let error = super::unreadable_scope(&stats);
    assert_eq!(error.code, super::ErrorCode::InvalidPattern, "{error:?}");
    assert!(error.message.contains("matching limit"), "{error:?}");
    // The correction is the hint's, in the command's own terms: localSearch
    // takes one command, so a field named there would be refused.
    let [hint] = error.hints.as_slice() else {
        panic!("one hint: {error:?}")
    };
    assert!(hint.contains("drop -P"), "{hint}");
    assert!(!hint.contains("regexEngine"), "{hint}");
}

/// A one-file refusal works with or without the optional read.
#[test]
fn a_one_file_hint_describes_the_read() {
    let hint = super::ONE_FILE_HINT;
    assert!(
        hint.contains("read the file in pages") && !hint.contains("localFetch"),
        "{hint}"
    );
    for key in INTERNAL_KEYS {
        assert!(!hint.contains(key), "{hint}");
    }
}
